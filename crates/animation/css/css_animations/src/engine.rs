//! Blink core/animation/css/css_animations.cc:2277-2420.
//! The style update selects changed elements. This base owns the ordering
//! of keyframes, transitions and their common script notifications.
use crate::scroll_timeline::ScrollTiming;
use crate::{image::ImageAnimationSample, objects::CSSAnimationObjects, sampling::*};
use animation_data::{interpolation::Phase, *};
use compositor_planning::*;
use cssom::CSSDeclaration;
use playback::CSSAnimationObjectState;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};
use transitions::{CSSTransitionEngine, CSSTransitionObject, ICSSTransitionEngine};
use web_animations::{script_animation::ScriptAnimations, ScriptAnimationSlot};

/// The document lends the same clock, event queue and in-progress paint batch
/// for CSS style updates, frame samples and Web Animations operations.
pub struct CSSAnimationContext<'a> {
    pub timeline: &'a mut dyn IAnimationTimelineEngine,
    pub script: &'a mut ScriptAnimationSlot,
    pub paint: &'a mut PaintBatch,
}

// Kept: CSSAnimations embedder service, impl in css_animations.
pub trait ICSSAnimationEngine {
    fn for_document(&self) -> Box<dyn ICSSAnimationEngine>;
    fn ScrollTimelineSources(&self) -> &[ScrollTimelineSource];
    fn ShouldScheduleScrollTimelineService(
        &self,
        snapshots: &[Option<ScrollTimelineSnapshot>],
    ) -> bool;
    fn UpdateScrollTimelines(
        &mut self,
        context: &mut CSSAnimationContext<'_>,
        snapshots: Vec<Option<ScrollTimelineSnapshot>>,
    ) -> AnimationOutput;
    fn BeginFrame(&mut self, context: &mut CSSAnimationContext<'_>) -> AnimationOutput;
    fn HasDocumentAnimations(&self) -> bool;
    fn UpdateAnimationTimingOnDemand(
        &mut self,
        context: &mut CSSAnimationContext<'_>,
    ) -> AnimationOutput;
    fn ApplyUpdate(
        &mut self,
        context: &mut CSSAnimationContext<'_>,
        update: CSSAnimationUpdate,
        start_time: Option<f64>,
    ) -> AnimationOutput;
    fn RunCSSAnimationObjects(
        &mut self,
        context: &mut CSSAnimationContext<'_>,
        operation: &mut dyn FnMut(&mut CSSAnimationObjects<'_>),
    ) -> AnimationOutput;
    fn CompositorCandidates(&self, time: &DocumentTime) -> Vec<CompositorAnimationCandidate>;
    fn PlanCompositorAnimationStarts(
        &mut self,
        time: &DocumentTime,
        bindings: &[CompositorAnimationBinding],
        time_ticks: &dyn Fn(Instant) -> TimeTicks,
    ) -> Vec<CompositorAnimationStart>;
    fn DidStartAnimationOnCompositor(
        &mut self,
        key: CompositorAnimationKey,
        property: CompositorTargetProperty,
        installation: CompositorAnimationInstallation,
    );
    fn UpdateCompositorAnimations(
        &mut self,
        time: &DocumentTime,
        time_ticks: &dyn Fn(Instant) -> TimeTicks,
    );
    fn HasCompositorAnimation(&self, node: u64, property: CompositorTargetProperty) -> bool;
    fn CancelAllCompositorAnimations(&mut self) -> Vec<u64>;
    fn TakeCompositorAnimationRemovals(&mut self) -> Vec<PropertyAnimationMutation>;
    fn TakeCompositorAnimationReplacements(&mut self) -> Vec<PropertyAnimationMutation>;
    fn MatchesImageSample(&self, previous: &ImageAnimationSample) -> bool;
    fn ImageSample(&self) -> ImageAnimationSample;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SampleTimelines {
    All,
    Document,
    Scroll,
}

/// A transition's endpoints stay fixed for the lifetime of its effect.
/// Retargeting creates a new effect, including on reversal.
pub(crate) struct TransitionSnapshot {
    curve: CompositorPropertyCurve,
    pub(crate) generation: u64,
}

pub struct CSSAnimationEngine {
    pub(crate) css_animations: BTreeMap<CSSAnimationKey, RetainedCSSAnimation>,
    scroll_sources: Vec<ScrollTimelineSource>,
    scroll_snapshots: Vec<Option<ScrollTimelineSnapshot>>,
    pub(crate) published_property_flags: Vec<AnimationPropertyFlags>,
    pub(crate) transitions: Box<dyn ICSSTransitionEngine>,
    pub(crate) transition_snapshots: BTreeMap<CompositorAnimationKey, TransitionSnapshot>,
    planner: Box<dyn ICompositorAnimationPlanningEngine>,
}
impl Default for CSSAnimationEngine {
    fn default() -> Self {
        Self::new(
            Box::new(CSSTransitionEngine::default()),
            Box::new(CompositorAnimationPlanningEngine::default()),
        )
    }
}

pub(crate) struct RetainedCSSAnimation {
    pub(crate) effect_id: u64,
    pub(crate) compositor_generation: u64,
    pub(crate) definition: CSSAnimationDefinition,
    pub(crate) scroll: Option<ScrollTiming>,
    /// Animation::start_time_ on the CSS timeline (seconds); `None` while
    /// the play is pending (Animation::PlayInternal leaves the start time
    /// unresolved and the hold time set until PendingAnimations::Update
    /// resolves it at a frame's timeline time, animation.cc /
    /// pending_animations.cc).
    pub(crate) start_time: Option<f64>,
    pub(crate) hold_time: f64,
    pub(crate) last_sample: Vec<CSSDeclaration>,
    /// AnimationEventDelegate::previous_phase_ / previous_iteration_
    /// (css_animations.cc:3524-3597).
    pub(crate) previous_phase: Phase,
    pub(crate) previous_iteration: Option<f64>,
    /// Compositor keyframe snapshot of `definition.keyframes`.
    pub(crate) compositor_curves: Option<Vec<CompositorPropertyCurve>>,
    /// The CSSAnimation's Animation state script sees
    /// (`css_animation_objects`).
    pub(crate) object: CSSAnimationObjectState,
}

impl RetainedCSSAnimation {
    fn CompositorKey(&self) -> CompositorAnimationKey {
        CompositorAnimationKey {
            node_id: self.definition.key.node_id,
            effect_id: self.effect_id,
        }
    }

    fn CompositedPropertyCount(&self, planner: &dyn ICompositorAnimationPlanningEngine) -> usize {
        self.compositor_curves
            .iter()
            .flatten()
            .filter(|curve| {
                planner.IsInstalled(
                    self.CompositorKey(),
                    CompositorTargetProperty::FromCurve(curve),
                )
            })
            .count()
    }

    /// Animation::CurrentTimeInternal on the CSS timeline at `now`: the
    /// hold time while paused or while the play is pending, else the
    /// timeline time since the start time.
    pub(crate) fn LocalTime(&self, now: f64) -> f64 {
        let local = self.Playback().LocalTime(self.TimelineTime(now));
        self.scroll.as_ref().map_or(local, |s| s.AtBoundary(local))
    }
}

impl ICSSAnimationEngine for CSSAnimationEngine {
    fn for_document(&self) -> Box<dyn ICSSAnimationEngine> {
        Box::new(Self::new(
            self.transitions.for_document(),
            self.planner.for_document(),
        ))
    }

    fn ScrollTimelineSources(&self) -> &[ScrollTimelineSource] {
        &self.scroll_sources
    }

    // cpp: scroll_snapshot_timeline.cc:151-159. Compare the new time
    // without advancing the snapshot or sampling twice in one lifecycle.
    fn ShouldScheduleScrollTimelineService(
        &self,
        snapshots: &[Option<ScrollTimelineSnapshot>],
    ) -> bool {
        assert_eq!(snapshots.len(), self.scroll_sources.len());
        self.scroll_snapshots
            .iter()
            .zip(snapshots)
            .enumerate()
            .any(|(index, (last, current))| {
                ScrollTiming::CurrentTime(*last) != ScrollTiming::CurrentTime(*current)
                    && self.css_animations.values().any(|effect| {
                        !effect.object.cancelled
                            && matches!(&effect.definition.timeline,
                                CSSAnimationTimeline::Scroll { source, .. }
                                    if source == &self.scroll_sources[index])
                    })
            })
    }

    // cpp: scroll_snapshot_timeline.cc:194-258. An unchanged snapshot does
    // not invalidate style or request document timeline service.
    fn UpdateScrollTimelines(
        &mut self,
        context: &mut CSSAnimationContext<'_>,
        snapshots: Vec<Option<ScrollTimelineSnapshot>>,
    ) -> AnimationOutput {
        assert_eq!(snapshots.len(), self.scroll_sources.len());
        if self.scroll_snapshots == snapshots {
            return AnimationOutput::default();
        }
        self.scroll_snapshots = snapshots;
        self.SampleTimelines(
            context,
            SampleTimelines::Scroll,
            TimingUpdateReason::ForAnimationFrame,
        )
    }

    fn BeginFrame(&mut self, context: &mut CSSAnimationContext<'_>) -> AnimationOutput {
        self.ResolvePendingCSSAnimationStartTimes(context);
        self.transitions
            .ResolvePendingStartTimes(context.timeline.Time().css_time, context.script);
        let mut output = self.SampleTimelines(
            context,
            SampleTimelines::Document,
            TimingUpdateReason::ForAnimationFrame,
        );
        let (samples, state) = self.SampleTransitions(
            context,
            TimingUpdateReason::ForAnimationFrame,
            AnimationOutput::default(),
        );
        output.Merge(samples);
        if state.in_effect_changed {
            self.UpdateAnimationFlags(context.timeline.Time().css_time, &mut output);
        }
        output
    }
    fn HasDocumentAnimations(&self) -> bool {
        !self.css_animations.is_empty() || self.transitions.HasTransitions()
    }
    fn UpdateAnimationTimingOnDemand(
        &mut self,
        context: &mut CSSAnimationContext<'_>,
    ) -> AnimationOutput {
        // Only the document clock advanced. Do not touch pending starts,
        // the last scroll snapshot or the next frame's event conditions.
        let reason = TimingUpdateReason::OnDemand;
        let mut output = self.SampleTimelines(context, SampleTimelines::Document, reason);
        output.Merge(
            self.SampleTransitions(context, reason, AnimationOutput::default())
                .0,
        );
        output
    }
    fn RunCSSAnimationObjects(
        &mut self,
        context: &mut CSSAnimationContext<'_>,
        operation: &mut dyn FnMut(&mut CSSAnimationObjects<'_>),
    ) -> AnimationOutput {
        let (changed, mut output) = self.RunObjects(context, operation);
        if changed {
            output.Merge(self.SampleCSSAnimations(context));
            output.Merge(
                self.SampleTransitions(
                    context,
                    TimingUpdateReason::ForAnimationFrame,
                    AnimationOutput::default(),
                )
                .0,
            );
            self.UpdateAnimationFlags(context.timeline.Time().css_time, &mut output);
            output.effects.push(AnimationEffect::RequestBeginFrame);
        }
        output
    }
    fn MatchesImageSample(&self, previous: &ImageAnimationSample) -> bool {
        self.Matches(previous)
    }
    fn ImageSample(&self) -> ImageAnimationSample {
        self.Capture()
    }
    /// CSSAnimations::MaybeApplyPendingUpdate (css_animations.cc) for the
    /// elements of one style update's CSSAnimationUpdate: only those
    /// elements' animations are started, updated or cancelled.
    fn ApplyUpdate(
        &mut self,
        context: &mut CSSAnimationContext<'_>,
        update: CSSAnimationUpdate,
        start_time: Option<f64>,
    ) -> AnimationOutput {
        if update.IsEmpty() {
            return AnimationOutput::default();
        }
        let CSSAnimationUpdate {
            elements,
            transitions,
        } = update;
        let mut output = AnimationOutput::default();
        if !elements.is_empty() {
            let affected = elements
                .iter()
                .map(|element| element.node_id)
                .collect::<BTreeSet<_>>();
            let definitions = elements
                .into_iter()
                .flat_map(|element| element.animations)
                .collect::<Vec<_>>();
            output.Merge(self.UpdateCSSAnimations(context, definitions, &affected, start_time));
        }
        if !transitions.is_empty() {
            // MaybeApplyPendingUpdate's transition half: cancelled and new
            // CSSTransitions, then their first sample on the document
            // timeline (Animation::Update(kTimingUpdateOnDemand)).
            let mut transition_output = AnimationOutput::default();

            let time = context.timeline.Time();
            self.transitions.ApplyUpdate(
                transitions,
                time.css_time,
                time.in_rendering_update,
                context.script,
                time.CSSTimelineTime(),
                &mut transition_output,
            );
            let (samples, state) = self.SampleTransitions(
                context,
                TimingUpdateReason::ForAnimationFrame,
                transition_output,
            );
            output.Merge(samples);
            if state.active {
                output.effects.push(AnimationEffect::RequestBeginFrame);
            }
        }
        self.UpdateAnimationFlags(context.timeline.Time().css_time, &mut output);
        // A CSSAnimation / CSSTransition the update cancelled settles its
        // promises and dispatches its cancel event with the next frame's
        // animation events (a style update outside a frame has no other
        // frame to wait for).
        if context
            .script
            .Get()
            .is_some_and(ScriptAnimations::HasNotifications)
        {
            output.effects.push(AnimationEffect::RequestBeginFrame);
        }
        output
    }

    fn CompositorCandidates(&self, time: &DocumentTime) -> Vec<CompositorAnimationCandidate> {
        self.css_animations
            .values()
            .filter_map(|effect| {
                // An idle (script-cancelled) CSSAnimation has no effect.
                // The cc planner currently installs only monotonic models.
                if effect.object.cancelled || !effect.HasDocumentTimeline() {
                    return None;
                }
                let curves = effect.compositor_curves.clone()?;
                let local_time = effect.LocalTime(time.css_time);
                // A running animation whose play is still pending has no
                // start time to hand the compositor: cc resolves it at its
                // first tick (KeyframeModel STARTING without a start time,
                // as Animation::StartAnimationOnCompositor passes no start
                // time for a pending animation).
                let pending = effect.Playback().Pending();
                // The play state the animation runs with: animation-play-
                // state, or script's after play() / pause().
                let mut timing = effect.definition.timing.clone();
                timing.play_state = if effect.IsPaused() {
                    CSSPlayState::Paused
                } else {
                    CSSPlayState::Running
                };
                Some(CompositorAnimationCandidate {
                    key: effect.CompositorKey(),
                    generation: effect.compositor_generation,
                    timing,
                    local_time,
                    sample_time: if pending { None } else { time.frame_time },
                    curves,
                })
            })
            .chain(
                self.transitions
                    .Objects()
                    .into_iter()
                    .filter_map(|transition| self.TransitionCandidate(transition, time)),
            )
            .collect()
    }

    fn PlanCompositorAnimationStarts(
        &mut self,
        time: &DocumentTime,
        bindings: &[CompositorAnimationBinding],
        time_ticks: &dyn Fn(Instant) -> TimeTicks,
    ) -> Vec<CompositorAnimationStart> {
        self.planner.PlanCompositorAnimationStarts(
            &self.CompositorCandidates(time),
            bindings,
            time_ticks,
        )
    }
    fn DidStartAnimationOnCompositor(
        &mut self,
        key: CompositorAnimationKey,
        property: CompositorTargetProperty,
        installation: CompositorAnimationInstallation,
    ) {
        self.planner
            .DidStartAnimationOnCompositor(key, property, installation);
    }
    fn UpdateCompositorAnimations(
        &mut self,
        time: &DocumentTime,
        time_ticks: &dyn Fn(Instant) -> TimeTicks,
    ) {
        if self.planner.HasCompositorState() {
            let candidates = self.CompositorCandidates(time);
            self.planner
                .UpdateCompositorAnimations(&candidates, time_ticks);
        }
    }
    fn HasCompositorAnimation(&self, node: u64, property: CompositorTargetProperty) -> bool {
        self.planner.HasCompositorAnimation(node, property)
    }
    fn CancelAllCompositorAnimations(&mut self) -> Vec<u64> {
        self.planner.CancelAllCompositorAnimations()
    }
    fn TakeCompositorAnimationRemovals(&mut self) -> Vec<PropertyAnimationMutation> {
        self.planner.TakeCompositorAnimationRemovals()
    }
    fn TakeCompositorAnimationReplacements(&mut self) -> Vec<PropertyAnimationMutation> {
        self.planner.TakeCompositorAnimationReplacements()
    }
}

impl CSSAnimationEngine {
    pub fn new(
        transitions: Box<dyn ICSSTransitionEngine>,
        planner: Box<dyn ICompositorAnimationPlanningEngine>,
    ) -> Self {
        Self {
            css_animations: BTreeMap::new(),
            scroll_sources: Vec::new(),
            scroll_snapshots: Vec::new(),
            published_property_flags: Vec::new(),
            transition_snapshots: BTreeMap::new(),
            transitions,
            planner,
        }
    }
    // CSSAnimationUpdate::NewTransition (css_animations.cc:2775-2805)
    // and CSSTransitionData::ConvertToTiming (css_transition_data.cc:22-28).
    fn TransitionCandidate(
        &self,
        transition: CSSTransitionObject<'_>,
        time: &DocumentTime,
    ) -> Option<CompositorAnimationCandidate> {
        let key = CompositorAnimationKey {
            node_id: transition.node_id,
            effect_id: transition.id,
        };
        let snapshot = self.transition_snapshots.get(&key)?;
        if transition.Phase(time.css_time) == Phase::After {
            return None;
        }
        let playback = transition.playback;
        Some(CompositorAnimationCandidate {
            key,
            generation: snapshot.generation,
            timing: CSSAnimationTiming {
                delay: transition.timing.delay,
                duration: transition.timing.duration,
                iterations: 1.0,
                direction: CSSPlaybackDirection::Normal,
                fill: CSSFillMode::Backwards,
                play_state: if playback.paused {
                    CSSPlayState::Paused
                } else {
                    CSSPlayState::Running
                },
                easing: transition.timing.easing.clone(),
            },
            local_time: playback.LocalTime(time.css_time),
            sample_time: if playback.Pending() {
                None
            } else {
                time.frame_time
            },
            curves: vec![snapshot.curve.clone()],
        })
    }

    fn SampleTransitions(
        &mut self,
        context: &mut CSSAnimationContext<'_>,
        reason: TimingUpdateReason,
        mut output: AnimationOutput,
    ) -> (AnimationOutput, transitions::TransitionSample) {
        let time = context.timeline.Time();
        let state = self.transitions.Sample(
            reason,
            time.css_time,
            context.script,
            time.CSSTimelineTime(),
            &mut output,
        );
        context.paint.RecordDocumentSamples(&mut output);
        (output, state)
    }

    /// Style supplies complete lists for the affected elements only.
    fn UpdateCSSAnimations(
        &mut self,
        context: &mut CSSAnimationContext<'_>,
        definitions: Vec<CSSAnimationDefinition>,
        affected: &BTreeSet<u64>,
        start_time: Option<f64>,
    ) -> AnimationOutput {
        let time = context.timeline.Time();
        let mut trace = browser_tracing::span("animation", "Animation.SynchronizeCSSAnimations");
        trace.set("existing", self.css_animations.len() as f64);
        trace.set("incoming", definitions.len() as f64);
        trace.set("affected_elements", affected.len() as f64);
        let mut incoming = definitions
            .into_iter()
            .map(|definition| (definition.key, definition))
            .collect::<BTreeMap<_, _>>();
        let removed = self
            .css_animations
            .keys()
            .filter(|key| affected.contains(&key.node_id) && !incoming.contains_key(key))
            .copied()
            .collect::<Vec<_>>();
        trace.set("removed", removed.len() as f64);
        let mut output = AnimationOutput::default();
        let timeline_time = time.CSSTimelineTime();
        for key in removed {
            if let Some(mut effect) = self.css_animations.remove(&key) {
                // Animation::cancel (CSSAnimations::MaybeApplyPendingUpdate's
                // cancelled animations): the CSSAnimation's finished promise
                // rejects and its cancel event queues.
                let pending = effect.Playback().Pending();
                effect
                    .object
                    .Cancel(context.script, effect.effect_id, pending, timeline_time);
                // Animation::cancel -> AnimationEventDelegate::OnEventCondition
                // with kPhaseNone: animationcancel unless it had finished.
                let local_time = effect.LocalTime(time.css_time);
                OnAnimationEventCondition(
                    &mut effect,
                    Phase::None,
                    None,
                    local_time,
                    &mut output.events,
                );
                if !effect.last_sample.is_empty() {
                    output.document.push(DocumentMutation::ApplyStyleBatch(vec![
                        AnimationStyleSample {
                            node_id: key.node_id,
                            effect_id: effect.effect_id,
                            cascade_origin: AnimationCascadeOrigin::Animation,
                            declarations: Vec::new(),
                        },
                    ]));
                }
            }
        }
        let mut retained = 0usize;
        let mut timing_changed = 0usize;
        let mut timing_change_mask = 0u32;
        let mut replaced = 0usize;
        for (key, definition) in incoming.iter_mut() {
            let replacing = self.css_animations.contains_key(key);
            if let Some(current) = self.css_animations.get_mut(key) {
                // css_animations.cc:1929-2014. Updating a keyframe model
                // keeps its animation, including start time and event phase.
                if current.definition.name == definition.name {
                    retained += 1;
                    if current.definition.keyframes != definition.keyframes {
                        current.compositor_curves = self.planner.Curves(definition);
                        current.compositor_generation =
                            current.compositor_generation.wrapping_add(1).max(1);
                    }
                    let was_paused = current.definition.timing.play_state == CSSPlayState::Paused;
                    let is_paused = definition.timing.play_state == CSSPlayState::Paused;
                    // CSSAnimation::ignore_css_play_state_ (css_animation.h):
                    // after script's play() / pause() the
                    // animation-play-state no longer drives the animation,
                    // nor does it revive one script cancelled.
                    let follows_css_play_state =
                        current.object.play_state_override.is_none() && !current.object.cancelled;
                    if was_paused != is_paused && follows_css_play_state {
                        if is_paused {
                            // Animation::pause: the hold time is the current
                            // time (the hold time itself while the play was
                            // still pending).
                            current.hold_time = current.LocalTime(time.css_time).max(0.0);
                            current.start_time = None;
                        } else {
                            // Animation::play from paused: pending again; the
                            // start time is the ready time minus the hold time
                            // (Animation::CommitPendingPlay), now when this
                            // style update runs in a rendering update, else at
                            // the next frame (ResolvePendingCSSAnimationStartTimes).
                            current.start_time = time
                                .in_rendering_update
                                .then(|| time.css_time - current.hold_time);
                        }
                    }
                    if !SameAnimationTiming(&current.definition.timing, &definition.timing) {
                        timing_changed += 1;
                        let difference = AnimationTimingDifferenceMask(
                            &current.definition.timing,
                            &definition.timing,
                        );
                        timing_change_mask |= difference;
                        browser_tracing::instant(
                            "animation",
                            "Animation.CSSAnimationTimingChanged",
                            &[
                                ("node_id", key.node_id as f64),
                                ("list_index", key.list_index as f64),
                                ("difference_mask", difference as f64),
                                (
                                    "old_play_state",
                                    (current.definition.timing.play_state == CSSPlayState::Paused)
                                        as u8 as f64,
                                ),
                                (
                                    "new_play_state",
                                    (definition.timing.play_state == CSSPlayState::Paused) as u8
                                        as f64,
                                ),
                                (
                                    "compositor_owned_properties",
                                    current.CompositedPropertyCount(self.planner.as_ref()) as f64,
                                ),
                                (
                                    "compositor_curve_count",
                                    current
                                        .compositor_curves
                                        .as_ref()
                                        .map_or(0, |curves| curves.len())
                                        as f64,
                                ),
                                ("generation", current.compositor_generation as f64),
                            ],
                        );
                        // Chromium updates the existing KeyframeModel when CSS
                        // timing changes. Rechrom replaces that model through
                        // the same stable animation identity and retained
                        // property-tree element. Ownership stays on the
                        // compositor so pause/resume cannot create a one-frame
                        // document-sequence fallback.
                        current.compositor_generation =
                            current.compositor_generation.wrapping_add(1).max(1);
                    }
                    if current.definition.timeline != definition.timeline {
                        // Animation::setTimeline (animation.cc:1194-1299).
                        // Realigning a running or finished effect must not
                        // retain the previous document clock's end hold.
                        current.object.ResetFinishHold();
                        current.scroll = None;
                        current.hold_time = 0.0;
                        current.start_time = start_time;
                    }
                    current.definition = definition.clone();
                    continue;
                }
            }
            replaced += usize::from(replacing);
            // A different animation at this list position: the old
            // CSSAnimation is cancelled (CancelAnimation in
            // CalculateAnimationUpdate) and its effect leaves the cascade.
            if let Some(mut old) = self.css_animations.remove(key) {
                let pending = old.Playback().Pending();
                old.object
                    .Cancel(context.script, old.effect_id, pending, timeline_time);
                let local_time = old.LocalTime(time.css_time);
                OnAnimationEventCondition(
                    &mut old,
                    Phase::None,
                    None,
                    local_time,
                    &mut output.events,
                );
                if !old.last_sample.is_empty() {
                    output.document.push(DocumentMutation::ApplyStyleBatch(vec![
                        AnimationStyleSample {
                            node_id: key.node_id,
                            effect_id: old.effect_id,
                            cascade_origin: AnimationCascadeOrigin::Animation,
                            declarations: Vec::new(),
                        },
                    ]));
                }
            }
            let effect_id = NextCSSEffectId();
            // cpp: third_party/blink/renderer/core/animation/keyframe_effect_model.cc
            //      KeyframeEffectModelBase::SnapshotAllCompositorKeyframesIfNecessary
            // The compositor keyframe values are snapshotted once per keyframe
            // model; a retained animation (equal keyframes) keeps them.
            let compositor_curves = self.planner.Curves(definition);
            browser_tracing::instant(
                "animation",
                "Animation.CSSAnimationPlayed",
                &[
                    ("node_id", key.node_id as f64),
                    ("list_index", key.list_index as f64),
                    ("timeline_time", time.css_time),
                    ("start_pending", start_time.is_none() as u8 as f64),
                    ("duration", definition.timing.duration),
                    ("delay", definition.timing.delay),
                ],
            );
            self.css_animations.insert(
                *key,
                RetainedCSSAnimation {
                    effect_id,
                    compositor_generation: 1,
                    definition: definition.clone(),
                    scroll: None,
                    start_time,
                    hold_time: 0.0,
                    last_sample: Vec::new(),
                    previous_phase: Phase::None,
                    previous_iteration: None,
                    compositor_curves,
                    object: CSSAnimationObjectState::default(),
                },
            );
        }
        trace.set("retained", retained as f64);
        trace.set("timing_changed", timing_changed as f64);
        trace.set("timing_change_mask", timing_change_mask as f64);
        trace.set("replaced", replaced as f64);
        trace.set(
            "compositor_owned",
            self.css_animations
                .values()
                .map(|effect| effect.CompositedPropertyCount(self.planner.as_ref()))
                .sum::<usize>() as f64,
        );
        let mut sources = BTreeMap::new();
        for effect in self.css_animations.values() {
            if let CSSAnimationTimeline::Scroll { source, .. } = &effect.definition.timeline {
                let group = sources.entry(source.Key()).or_insert_with(Vec::new);
                if !group.contains(&source) {
                    group.push(source);
                }
            }
        }
        // Source registration follows attachment, not the frame clock.
        // Retain the existing snapshot when the style update keeps a source.
        let sources = sources.into_values().flatten().cloned().collect::<Vec<_>>();
        if sources != self.scroll_sources {
            self.scroll_snapshots = sources
                .iter()
                .map(|source| {
                    let index = source.IndexIn(&self.scroll_sources)?;
                    self.scroll_snapshots[index]
                })
                .collect();
            self.scroll_sources = sources;
        }
        output.Merge(self.SampleCSSAnimations(context));
        output
    }

    /// Blink core/animation/css/css_animations.cc:2139-2236. Publish the
    /// union once, after both halves of a CSS update. Completed transitions
    /// remain observable to script but no longer affect the property tree.
    fn UpdateAnimationFlags(&mut self, now: f64, output: &mut AnimationOutput) {
        let mut flags = BTreeMap::<u64, (bool, bool)>::new();
        for effect in self
            .css_animations
            .values()
            .filter(|effect| !effect.object.cancelled)
        {
            for declaration in effect
                .definition
                .keyframes
                .iter()
                .flat_map(|keyframe| &keyframe.declarations)
            {
                let entry = flags.entry(effect.definition.key.node_id).or_default();
                match declaration.property.as_str() {
                    "transform" => entry.0 = true,
                    "opacity" => entry.1 = true,
                    _ => {}
                }
            }
        }
        let mut previous = std::mem::take(&mut self.transition_snapshots);
        for transition in self.transitions.Objects() {
            if transition.Phase(now) == Phase::After {
                continue;
            }
            match transition.property {
                "transform" => flags.entry(transition.node_id).or_default().0 = true,
                "opacity" => flags.entry(transition.node_id).or_default().1 = true,
                _ => continue,
            }
            if transition.timing.duration <= 0.0 {
                continue;
            }
            let key = CompositorAnimationKey {
                node_id: transition.node_id,
                effect_id: transition.id,
            };
            if let Some(snapshot) = previous.remove(&key) {
                self.transition_snapshots.insert(key, snapshot);
            } else if let Some(curve) =
                self.planner
                    .TransitionCurve(transition.property, transition.from, transition.to)
            {
                self.transition_snapshots.insert(
                    key,
                    TransitionSnapshot {
                        curve,
                        generation: 1,
                    },
                );
            }
        }
        for key in previous.keys() {
            self.planner.CancelEffect(*key);
        }
        let flags = flags
            .into_iter()
            .filter_map(|(node_id, (transform, opacity))| {
                (transform || opacity).then_some(AnimationPropertyFlags {
                    node_id,
                    transform,
                    opacity,
                })
            })
            .collect::<Vec<_>>();
        if flags != self.published_property_flags {
            self.published_property_flags = flags.clone();
            output
                .document
                .push(DocumentMutation::SetPropertyFlags(flags));
        }
    }

    /// PendingAnimations::Update -> Animation::NotifyReady(ready_time) ->
    /// CommitPendingPlay (animation.cc): each running CSS animation whose
    /// play is pending takes the start time `css_time - hold_time`.

    fn ResolvePendingCSSAnimationStartTimes(&mut self, context: &mut CSSAnimationContext<'_>) {
        let now = context.timeline.Time().css_time;
        for effect in self.css_animations.values_mut() {
            if !effect.HasDocumentTimeline() || !effect.Playback().Pending() {
                continue;
            }
            let start_time = now - effect.hold_time;
            effect.start_time = Some(start_time);
            // CommitPendingPlay resolves the CSSAnimation's ready promise.
            effect.object.ResolveReady(context.script, effect.effect_id);
            browser_tracing::instant(
                "animation",
                "Animation.CSSAnimationStartTimeResolved",
                &[
                    ("node_id", effect.definition.key.node_id as f64),
                    ("list_index", effect.definition.key.list_index as f64),
                    ("timeline_time", now),
                    ("start_time", start_time),
                    ("duration", effect.definition.timing.duration),
                ],
            );
        }
    }

    fn SampleCSSAnimations(&mut self, context: &mut CSSAnimationContext<'_>) -> AnimationOutput {
        self.SampleTimelines(
            context,
            SampleTimelines::All,
            TimingUpdateReason::ForAnimationFrame,
        )
    }

    fn SampleTimelines(
        &mut self,
        context: &mut CSSAnimationContext<'_>,
        timelines: SampleTimelines,
        reason: TimingUpdateReason,
    ) -> AnimationOutput {
        let time = context.timeline.Time();
        let mut output = AnimationOutput::default();
        let mut active = false;
        let mut time_to_next_effect: Option<f64> = None;
        let for_frame = reason == TimingUpdateReason::ForAnimationFrame;

        let timeline_time = time.CSSTimelineTime();
        for effect in self.css_animations.values_mut() {
            let document = effect.HasDocumentTimeline();
            if (document && timelines == SampleTimelines::Scroll)
                || (!document && timelines == SampleTimelines::Document)
            {
                continue;
            }
            if !document && !effect.object.cancelled {
                // Animation::OnValidateSnapshot (animation.cc:2938-3050).
                let old = effect.scroll.take();
                if let CSSAnimationTimeline::Scroll { source, .. } = &effect.definition.timeline {
                    let index = source.IndexIn(&self.scroll_sources).unwrap();
                    effect.scroll = self.scroll_snapshots[index]
                        .and_then(|snapshot| ScrollTiming::Resolve(&effect.definition, snapshot));
                }
                if let Some(scroll) = &effect.scroll {
                    if !effect.IsPaused() {
                        effect.start_time = Some(scroll.start_time);
                    }
                    if old.is_none() {
                        effect.object.ResolveReady(context.script, effect.effect_id);
                    }
                } else {
                    effect.start_time = None;
                }
                if timelines == SampleTimelines::Scroll && old == effect.scroll {
                    continue;
                }
            }
            if effect.object.cancelled || !effect.HasActiveTimeline() {
                // Idle animations and inactive timelines contribute no style.
                if !effect.last_sample.is_empty() {
                    effect.last_sample.clear();
                    let sample = AnimationStyleSample {
                        node_id: effect.definition.key.node_id,
                        effect_id: effect.effect_id,
                        cascade_origin: AnimationCascadeOrigin::Animation,
                        declarations: Vec::new(),
                    };

                    output
                        .document
                        .push(DocumentMutation::ApplyStyleBatch(vec![sample]));
                }
                continue;
            }
            if for_frame && document {
                effect
                    .object
                    .UpdateFinishHold(effect.Playback(), time.css_time);
            }
            let local_time = effect.LocalTime(time.css_time);
            // Blink core/animation at 6c1d401fcca5:
            // Animation::Update (animation.cc:3269-3295) advances inherited
            // time even for a composited effect. On a change, UpdateInheritedTime
            // (animation_effect.cc:321-375) samples the in-effect keyframes
            // (keyframe_effect.cc:698-755,772-781). Compositor ownership
            // affects when to service the next frame (animation.cc:3362-3385),
            // not the style sample for the current frame.
            let sample = SampleCSSAnimation(effect, local_time, &mut output.unsupported);
            if for_frame {
                // The timeline update's event conditions
                // (AnimationEffect::UpdateInheritedTime -> EventDelegate::
                // OnEventCondition).
                let (phase, iteration) =
                    AnimationPhaseAndIteration(effect.Timing(), local_time, effect.EndAligned());
                OnAnimationEventCondition(effect, phase, iteration, local_time, &mut output.events);
                // Animation::Update -> UpdateFinishedState for the
                // CSSAnimation (animation.cc:2029-2133): its finished promise
                // and finish event.
                let finished = effect
                    .Playback()
                    .Finished(effect.TimelineTime(time.css_time));
                effect.object.UpdateFinishedState(
                    context.script,
                    effect.effect_id,
                    finished,
                    Some(local_time * 1000.0),
                    timeline_time,
                );
                let has_main_thread_property = sample.declarations.iter().any(|declaration| {
                    let property = match declaration.property.as_str() {
                        "transform" => CompositorTargetProperty::Transform,
                        "opacity" => CompositorTargetProperty::Opacity,
                        _ => return true,
                    };
                    !self
                        .planner
                        .CanSkipMainThread(effect.CompositorKey(), property)
                });
                active |=
                    document && sample.active && !effect.IsPaused() && has_main_thread_property;
                // DocumentTimeline::ScheduleNextService's per-animation
                // Animation::TimeToEffectChange: an animation whose properties
                // all run on the compositor still needs the main thread at its
                // next phase or iteration change, to queue its events and drop
                // its effect.
                if let Some(time) =
                    TimeToEffectChange(effect, phase, local_time, !has_main_thread_property)
                {
                    time_to_next_effect =
                        Some(time_to_next_effect.map_or(time, |next: f64| next.min(time)));
                }
            }
            if sample.declarations != effect.last_sample {
                effect.last_sample = sample.declarations.clone();
                let sample = AnimationStyleSample {
                    node_id: effect.definition.key.node_id,
                    effect_id: effect.effect_id,
                    cascade_origin: AnimationCascadeOrigin::Animation,
                    declarations: sample.declarations,
                };

                output
                    .document
                    .push(DocumentMutation::ApplyStyleBatch(vec![sample]));
            }
        }

        if for_frame && timelines != SampleTimelines::Scroll {
            // Animation::TimeToEffectChange (animation.cc:3362-3385) and
            // DocumentTimeline::ScheduleNextService (document_timeline.cc:111-144).
            // One document deadline covers keyframes and transitions. A
            // running transition needs its end event even when cc draws it.
            for transition in self.transitions.Objects() {
                if transition.playback.paused {
                    continue;
                }
                let key = CompositorAnimationKey {
                    node_id: transition.node_id,
                    effect_id: transition.id,
                };
                let local = transition.playback.LocalTime(time.css_time);
                let delay = match transition.Phase(time.css_time) {
                    Phase::None | Phase::After => continue,
                    _ if transition.playback.Pending() => 0.0,
                    Phase::Before => transition.timing.delay - local,
                    Phase::Active => {
                        let skip_main =
                            self.transition_snapshots.get(&key).is_some_and(|snapshot| {
                                self.planner.CanSkipMainThread(
                                    key,
                                    CompositorTargetProperty::FromCurve(&snapshot.curve),
                                )
                            });
                        if skip_main {
                            transition.playback.effect_end - local
                        } else {
                            0.0
                        }
                    }
                };
                time_to_next_effect =
                    Some(time_to_next_effect.map_or(delay, |next| next.min(delay)));
            }
            active |= context.timeline.ScheduleNextService(time_to_next_effect);
        }
        context.paint.RecordDocumentSamples(&mut output);
        if active {
            output.effects.push(AnimationEffect::RequestBeginFrame);
        }
        output
    }
}
