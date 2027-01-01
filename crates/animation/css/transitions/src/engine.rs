//! CSS transitions of the document timeline.
//!
//! cpp: third_party/blink/renderer/core/animation/css/css_animations.cc
//! (pinned 6c1d401fcca5e1b0030563a90c2f2bba168e0c15).
//!
//! Blink's CSSAnimations::CalculateTransitionUpdate splits here along the
//! Style / Animation boundary. Style compares the element's before-change
//! and after-change ComputedStyle (CalculateTransitionUpdateForProperty,
//! ...ForStandardProperty, ...ForAll) and sends, per changed property, the
//! two computed values with the transition's timing
//! (`ElementCSSTransitionUpdate`). This module owns what reads the running
//! CSSTransition objects (CSSAnimations::transitions_, the RunningTransition
//! records): the "running transition already ends at the after-change value"
//! test, cancellation, the before-change value under a running transition
//! (CalculateBeforeChangeStyle samples the running transitions at the
//! current time), the reversing shortening factor
//! (css_animations.cc:2749-2773), and MaybeApplyPendingUpdate
//! (css_animations.cc:2416-2503). Each CSSTransition is a two-keyframe
//! TransitionKeyframeEffectModel (from -> to) with backwards fill
//! (css_transition_data.cc:24-30), sampled through the same interpolation as
//! the CSS animations and published as the Transition cascade origin. Its
//! TransitionEventDelegate (css_animations.cc:3608-3702) queues the
//! transitionrun / transitionstart / transitionend / transitioncancel events.
#![allow(non_snake_case)]

use animation_data::{
    interpolation::{ApplyEasing, CalculatePhase, InterpolateValue, Phase},
    *,
};
use cssom::CSSDeclaration;
use foundation::{hash_table::HashTable, StableSort};
use playback::{CSSAnimationObjectState, CSSAnimationPlayback, CSSPlaybackMut};
use std::collections::BTreeMap;
use web_animations::ScriptAnimationSlot;
/// css_animations.cc:723-726 StartTimeFromDelay.
fn StartTimeFromDelay(delay: f64) -> f64 {
    if delay < 0.0 {
        -delay
    } else {
        0.0
    }
}

/// CSSAnimations::RunningTransition (css_animations.h) with its CSSTransition
/// and KeyframeEffect: the effect's model is `from` -> `to`.
struct RunningTransition {
    effect_id: u64,
    from: String,
    to: String,
    reversing_adjusted_start_value: String,
    reversing_shortening_factor: f64,
    timing: CSSTransitionTiming,
    /// The CSSTransition's start time on the document timeline; None while
    /// its play is pending (Animation::play leaves the start time unresolved
    /// with a zero hold time until PendingAnimations::Update gives it the
    /// frame's timeline time, animation.cc / pending_animations.cc).
    start_time: Option<f64>,
    /// Animation::hold_time_ (seconds): the current time while the play is
    /// pending (zero for a new transition) or while script paused it.
    hold_time: f64,
    last_sample: Vec<CSSDeclaration>,
    /// TransitionEventDelegate::previous_phase_.
    previous_phase: Phase,
    /// CSSTransition::transition_generation_ (css_transition.cc:13-24): the
    /// document's transition generation of the style update that started
    /// it (DocumentAnimations::TransitionGeneration, css_animations.cc:
    /// 2474-2481).
    generation: u64,
    /// The CSSTransition's Animation state script sees
    /// (`css_animation_objects`).
    object: CSSAnimationObjectState,
}

impl RunningTransition {
    /// The Animation timing of the CSSTransition (`css_animation_objects`).
    fn Playback(&self) -> CSSAnimationPlayback {
        CSSAnimationPlayback {
            start_time: self.start_time,
            hold_time: self.hold_time,
            finish_hold_time: self.object.finish_hold_time,
            paused: self.object.IsPaused(CSSPlayState::Running),
            cancelled: self.object.cancelled,
            effect_end: (self.timing.delay + self.timing.duration.max(0.0)).max(0.0),
        }
    }

    /// Animation::CurrentTimeInternal: the hold time while the play is
    /// pending or script paused the transition, else the timeline time
    /// since the start time.
    fn LocalTime(&self, now: f64) -> f64 {
        self.Playback().LocalTime(now)
    }

    fn Phase(&self, local_time: f64) -> Phase {
        CalculatePhase(local_time, self.timing.delay, self.timing.duration.max(0.0))
    }

    /// AnimationEffect::Progress: the eased iteration progress, with the
    /// transition's backwards fill; null in the after phase (no forwards
    /// fill).
    fn Progress(&self, local_time: f64) -> Option<f64> {
        match self.Phase(local_time) {
            Phase::Before => Some(ApplyEasing(&self.timing.easing, 0.0)),
            Phase::Active => {
                let duration = self.timing.duration;
                let progress = if duration > 0.0 {
                    ((local_time - self.timing.delay) / duration).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                Some(ApplyEasing(&self.timing.easing, progress))
            }
            Phase::After | Phase::None => None,
        }
    }

    /// The TransitionKeyframeEffectModel's sample at `local_time`: nothing in
    /// the after phase.
    fn SampleValue(&self, property: &str, local_time: f64) -> Option<String> {
        let progress = self.Progress(local_time)?;
        Some(TransitionValue(property, &self.from, &self.to, progress))
    }

    /// CSSAnimations::TransitionEventDelegate::OnEventCondition
    /// (css_animations.cc:3608-3686). Rechrom has no
    /// Document::HasListenerType: every event is queued.
    fn OnEventCondition(
        &mut self,
        node_id: u64,
        property: &str,
        current_phase: Phase,
        local_time: f64,
        events: &mut Vec<CSSAnimationEvent>,
    ) {
        if current_phase == self.previous_phase {
            return;
        }
        let previous = self.previous_phase;
        let mut enqueue = |event_type: &'static str, elapsed_time: f64| {
            events.push(CSSAnimationEvent {
                node_id,
                event_type,
                detail: CSSAnimationEventDetail::Transition {
                    property_name: property.to_owned(),
                    elapsed_time,
                },
            });
        };
        let start = StartTimeFromDelay(self.timing.delay);
        let duration = self.timing.duration;
        if previous == Phase::None {
            enqueue("transitionrun", start);
        }
        if matches!(current_phase, Phase::Active | Phase::After)
            && matches!(previous, Phase::None | Phase::Before)
        {
            enqueue("transitionstart", start);
        } else if matches!(current_phase, Phase::Active | Phase::Before) && previous == Phase::After
        {
            // Progressing backwards: started at the end position.
            enqueue("transitionstart", duration);
        }
        if current_phase == Phase::After
            && matches!(previous, Phase::Active | Phase::Before | Phase::None)
        {
            enqueue("transitionend", duration);
        } else if current_phase == Phase::Before && matches!(previous, Phase::Active | Phase::After)
        {
            enqueue("transitionend", start);
        }
        if current_phase == Phase::None && previous != Phase::After {
            // TimingCalculations::CalculateActiveTime with FillMode::BOTH at
            // the cancel time and the previous phase.
            let active_time = match previous {
                Phase::Before | Phase::None => 0.0,
                Phase::Active => (local_time - self.timing.delay).clamp(0.0, duration.max(0.0)),
                Phase::After => duration.max(0.0),
            };
            enqueue("transitioncancel", active_time);
        }
        self.previous_phase = current_phase;
    }
}

/// The transition's two-keyframe interpolation at eased `progress`
/// (TransitionKeyframeEffectModel through the CSS interpolation types; a
/// pair without a smooth interpolation flips at 0.5, as
/// CSSDefaultInterpolationType does for allow-discrete transitions).
fn TransitionValue(property: &str, from: &str, to: &str, progress: f64) -> String {
    InterpolateValue(property, from, to, progress)
        .unwrap_or_else(|| (if progress < 0.5 { from } else { to }).to_owned())
}

/// CSSAnimations::transitions_ of every element of the Document, keyed by
/// element and PropertyHandle.
#[derive(Default)]
pub struct CSSTransitionEngine {
    transitions: BTreeMap<u64, HashTable<PropertyHandle, Box<RunningTransition>>>,
    /// DocumentAnimations::transition_generation_: advanced by each style
    /// update that starts transitions.
    generation: u64,
}

/// One CSSTransition as its script object reads it.
pub struct CSSTransitionObject<'a> {
    pub id: u64,
    pub node_id: u64,
    pub property: &'a str,
    pub generation: u64,
    pub from: &'a str,
    pub to: &'a str,
    pub timing: &'a CSSTransitionTiming,
    pub playback: CSSAnimationPlayback,
}

/// CSSAnimationUpdate::NewTransition (css_animation_update.h).
struct NewTransition {
    from: String,
    to: String,
    reversing_adjusted_start_value: String,
    reversing_shortening_factor: f64,
    timing: CSSTransitionTiming,
}

/// Phase changes are independent of event delivery and on-demand reads.
#[derive(Default)]
pub struct TransitionSample {
    pub active: bool,
    pub in_effect_changed: bool,
}

impl CSSTransitionObject<'_> {
    pub fn Phase(&self, now: f64) -> Phase {
        CalculatePhase(
            self.playback.LocalTime(now),
            self.timing.delay,
            self.timing.duration.max(0.0),
        )
    }
}

// Kept: CSSAnimations transition service, impl in transitions.
pub trait ICSSTransitionEngine {
    fn for_document(&self) -> Box<dyn ICSSTransitionEngine>;
    fn ApplyUpdate(
        &mut self,
        elements: Vec<ElementCSSTransitionUpdate>,
        now: f64,
        start_now: bool,
        script: &mut ScriptAnimationSlot,
        timeline_time: Option<f64>,
        output: &mut AnimationOutput,
    );
    fn HasTransitions(&self) -> bool;
    fn ResolvePendingStartTimes(&mut self, now: f64, script: &mut ScriptAnimationSlot);
    fn Sample(
        &mut self,
        reason: TimingUpdateReason,
        now: f64,
        script: &mut ScriptAnimationSlot,
        timeline_time: Option<f64>,
        output: &mut AnimationOutput,
    ) -> TransitionSample;
    fn Objects(&self) -> Vec<CSSTransitionObject<'_>>;
    fn Find(&self, id: u64) -> Option<CSSTransitionObject<'_>>;
    fn PlaybackMut(&mut self, id: u64) -> Option<CSSPlaybackMut<'_>>;
    fn CancelFromScript(
        &mut self,
        id: u64,
        now: f64,
        script: &mut ScriptAnimationSlot,
        timeline_time: Option<f64>,
        output: &mut AnimationOutput,
    ) -> bool;
    fn ImageSamples(&self) -> Box<dyn Iterator<Item = (u64, &[CSSDeclaration])> + '_>;
}
impl CSSTransitionEngine {
    fn Running(&self) -> impl Iterator<Item = (u64, &PropertyHandle, &RunningTransition)> {
        self.transitions.iter().flat_map(|(&node, table)| {
            table
                .Entries()
                .map(move |(key, value)| (node, key, value.as_ref()))
        })
    }

    fn RunningMut(
        &mut self,
    ) -> impl Iterator<Item = (u64, &PropertyHandle, &mut RunningTransition)> {
        self.transitions.iter_mut().flat_map(|(&node, table)| {
            table
                .EntriesMut()
                .map(move |(key, value)| (node, key, value.as_mut()))
        })
    }

    fn Object<'a>(
        node_id: u64,
        property: &'a str,
        running: &'a RunningTransition,
    ) -> CSSTransitionObject<'a> {
        CSSTransitionObject {
            id: running.effect_id,
            node_id,
            property,
            generation: running.generation,
            from: &running.from,
            to: &running.to,
            timing: &running.timing,
            playback: running.Playback(),
        }
    }
}
impl ICSSTransitionEngine for CSSTransitionEngine {
    fn for_document(&self) -> Box<dyn ICSSTransitionEngine> {
        Box::new(Self::default())
    }
    fn ImageSamples(&self) -> Box<dyn Iterator<Item = (u64, &[CSSDeclaration])> + '_> {
        Box::new(
            self.Running()
                .filter(|(_, _, transition)| !transition.last_sample.is_empty())
                .map(|(node, _, transition)| (node, transition.last_sample.as_slice())),
        )
    }
    /// The transition half of CSSAnimations::CalculateTransitionUpdate that
    /// reads the running transitions, then MaybeApplyPendingUpdate, for one
    /// style update's elements. `now` is the document timeline time in
    /// seconds. A new transition starts at `now` when the style update runs
    /// inside the rendering update of the frame `now` belongs to (that
    /// frame's PendingAnimations::Update starts it); otherwise (a style
    /// update forced between frames) its play stays pending until the next
    /// frame's timeline time (`ResolvePendingStartTimes`).
    fn ApplyUpdate(
        &mut self,
        elements: Vec<ElementCSSTransitionUpdate>,
        now: f64,
        start_now: bool,
        script: &mut ScriptAnimationSlot,
        timeline_time: Option<f64>,
        output: &mut AnimationOutput,
    ) {
        let mut trace = browser_tracing::span("animation", "Animation.ApplyCSSTransitionUpdate");
        trace.set("elements", elements.len() as f64);
        let mut started = 0usize;
        let mut cancelled_count = 0usize;
        for element in elements {
            let node_id = element.node_id;
            // CSSAnimationUpdate::NewTransitionMap and CancelledTransitions
            // (css_animation_update.h:279-283,384-385). Event delegates
            // observe these tables' iteration order during the style update.
            let mut cancelled = HashTable::<PropertyHandle, ()>::default();
            let mut new_transitions = HashTable::<PropertyHandle, Box<NewTransition>>::default();
            let active = self.transitions.get(&node_id);
            for entry in element.properties {
                let running = active.and_then(|table| table.Get(&entry.property));
                // css_animations.cc:2589-2605: a running transition that
                // already ends at the after-change value continues.
                if let Some(running) = running {
                    if running.to == entry.after {
                        continue;
                    }
                    cancelled.Set(entry.property.clone(), ());
                }
                // css_animations.cc:2607-2611.
                let Some(mut timing) = entry.timing else {
                    continue;
                };
                // CalculateBeforeChangeStyle (css_animations.cc:3079-3183):
                // the base value under the running transition sampled now.
                let before = running
                    .and_then(|running| {
                        running.SampleValue(entry.property.Name(), running.LocalTime(now))
                    })
                    .unwrap_or_else(|| entry.before.clone());
                // css_animations.cc:2613-2618.
                if before == entry.after {
                    continue;
                }
                // css_animations.cc:2654-2664: no smooth interpolation and no
                // allow-discrete starts no transition.
                if !entry.allow_discrete
                    && !CanInterpolate(entry.property.Name(), &before, &entry.after)
                {
                    new_transitions.erase(&entry.property);
                    continue;
                }
                // css_animations.cc:2735-2747.
                if timing.delay + timing.duration <= 0.0 {
                    new_transitions.erase(&entry.property);
                    continue;
                }
                // css_animations.cc:2749-2773: an interrupted transition
                // reversing to its start value is shortened.
                let mut reversing_adjusted_start_value = before.clone();
                let mut reversing_shortening_factor = 1.0;
                if let Some(running) = running {
                    if running.reversing_adjusted_start_value == entry.after {
                        if let Some(progress) = running.Progress(running.LocalTime(now)) {
                            reversing_adjusted_start_value = running.to.clone();
                            reversing_shortening_factor = (progress
                                * running.reversing_shortening_factor
                                + (1.0 - running.reversing_shortening_factor))
                                .clamp(0.0, 1.0);
                            timing.duration *= reversing_shortening_factor;
                            if timing.delay < 0.0 {
                                timing.delay *= reversing_shortening_factor;
                            }
                        }
                    }
                }
                new_transitions.Set(
                    entry.property,
                    Box::new(NewTransition {
                        from: before,
                        to: entry.after,
                        reversing_adjusted_start_value,
                        reversing_shortening_factor,
                        timing,
                    }),
                );
            }
            // css_animations.cc:3064-3073: running transitions of properties
            // the transition-property list no longer names are cancelled.
            // A listed running transition that is inactive (its after phase)
            // finishes (css_animations.cc:3070-3072).
            if active.is_none() && new_transitions.IsEmpty() {
                continue;
            }
            let transitions = self.transitions.entry(node_id).or_default();
            let mut finished = HashTable::<PropertyHandle, ()>::default();
            for (property, running) in transitions.Entries() {
                let listed = element
                    .listed_properties
                    .as_ref()
                    .is_none_or(|listed| listed.iter().any(|name| name == property.Name()));
                if !listed {
                    cancelled.Set(property.clone(), ());
                } else if running.Phase(running.LocalTime(now)) == Phase::After {
                    finished.Set(property.clone(), ());
                }
            }
            // MaybeApplyPendingUpdate (css_animations.cc:2416-2439): the
            // cancelled transitions, with their transitioncancel event.
            for (property, ()) in cancelled.IntoEntries() {
                if let Some(mut running) = transitions.Take(&property) {
                    cancelled_count += 1;
                    let local_time = running.LocalTime(now);
                    // MaybeApplyPendingUpdate cancels the CSSTransition
                    // (Animation::cancel, css_animations.cc:2416-2439): its
                    // finished promise rejects and the cancel event queues.
                    let pending = running.Playback().Pending();
                    running
                        .object
                        .Cancel(script, running.effect_id, pending, timeline_time);
                    running.OnEventCondition(
                        node_id,
                        property.Name(),
                        Phase::None,
                        local_time,
                        &mut output.events,
                    );
                    if !running.last_sample.is_empty() {
                        output.document.push(DocumentMutation::ApplyStyleBatch(vec![
                            AnimationStyleSample {
                                node_id,
                                effect_id: running.effect_id,
                                cascade_origin: AnimationCascadeOrigin::Transition,
                                declarations: Vec::new(),
                            },
                        ]));
                    }
                }
            }
            // css_animations.cc:2441-2452. A cancelled transition may
            // also have finished. Take it only after processing cancellation.
            for (property, ()) in finished.IntoEntries() {
                transitions.erase(&property);
            }
            // CSSAnimations::MaybeApplyPendingUpdate (css_animations.cc:
            // 2455-2503). One generation for this element's new transitions.
            let mut generation = None;
            for (property, transition) in new_transitions.IntoEntries() {
                started += 1;
                let generation = *generation.get_or_insert_with(|| {
                    self.generation += 1;
                    self.generation
                });
                let effect_id = NextCSSEffectId();
                let mut running = RunningTransition {
                    effect_id,
                    from: transition.from,
                    to: transition.to,
                    reversing_adjusted_start_value: transition.reversing_adjusted_start_value,
                    reversing_shortening_factor: transition.reversing_shortening_factor,
                    timing: transition.timing,
                    start_time: start_now.then_some(now),
                    hold_time: 0.0,
                    last_sample: Vec::new(),
                    previous_phase: Phase::None,
                    generation,
                    object: CSSAnimationObjectState::default(),
                };
                // EventTimingMatchingHTML (css_animations.cc:2491-2502).
                // Queue the initial event conditions here. Later timeline
                // samples use composite order and see the recorded phase.
                let local = running.LocalTime(now);
                running.OnEventCondition(
                    node_id,
                    property.Name(),
                    running.Phase(local),
                    local,
                    &mut output.events,
                );
                transitions.Set(property, Box::new(running));
            }
            if transitions.IsEmpty() {
                self.transitions.remove(&node_id);
            }
        }
        trace.set("started", started as f64);
        trace.set("cancelled", cancelled_count as f64);
    }

    fn HasTransitions(&self) -> bool {
        !self.transitions.is_empty()
    }
    /// PendingAnimations::Update (pending_animations.cc) for the transitions
    /// a style update between frames played: their start time is the
    /// timeline time `now` of the first frame that renders them.
    fn ResolvePendingStartTimes(&mut self, now: f64, script: &mut ScriptAnimationSlot) {
        for (_, _, running) in self.RunningMut() {
            if !running.Playback().Pending() {
                continue;
            }
            // Animation::CommitPendingPlay (animation.cc:1086-1145): the
            // start time is the ready time minus the hold time, and the
            // ready promise resolves.
            running.start_time = Some(now - running.hold_time);
            running.object.ResolveReady(script, running.effect_id);
        }
    }

    /// The running CSSTransitions in CSSAnimations order: by element, then
    /// transition generation, then property name
    /// (Animation::HasLowerCompositeOrdering, animation.cc:996-1008, sorts
    /// them that way within one owning element).
    fn Objects(&self) -> Vec<CSSTransitionObject<'_>> {
        let mut objects = self
            .Running()
            .map(|(node_id, property, running)| Self::Object(node_id, property.Name(), running))
            .collect::<Vec<_>>();
        objects.stable_sort_by(|left, right| {
            (left.node_id, left.generation, &left.property).cmp(&(
                right.node_id,
                right.generation,
                &right.property,
            ))
        });
        objects
    }

    /// The running CSSTransition whose object (effect) id is `id`.
    fn Find(&self, id: u64) -> Option<CSSTransitionObject<'_>> {
        self.Running()
            .find(|(_, _, running)| running.effect_id == id)
            .map(|(node_id, property, running)| Self::Object(node_id, property.Name(), running))
    }

    /// The Animation state of the CSSTransition `id`, for one script
    /// operation (`css_animation_objects`).
    fn PlaybackMut(&mut self, id: u64) -> Option<CSSPlaybackMut<'_>> {
        let (_, _, running) = self
            .RunningMut()
            .find(|(_, _, running)| running.effect_id == id)?;
        let effect_end = running.Playback().effect_end;
        Some(CSSPlaybackMut {
            start_time: &mut running.start_time,
            hold_time: &mut running.hold_time,
            object: &mut running.object,
            css_play_state: CSSPlayState::Running,
            effect_end,
        })
    }

    /// Animation::cancel from script on the CSSTransition `id`
    /// (animation.cc:3388-3434): the transition leaves
    /// CSSAnimations::transitions_ (its effect leaves the cascade) with its
    /// transitioncancel event, its finished promise rejects and the cancel
    /// event queues. Returns whether the transition existed.
    fn CancelFromScript(
        &mut self,
        id: u64,
        now: f64,
        script: &mut ScriptAnimationSlot,
        timeline_time: Option<f64>,
        output: &mut AnimationOutput,
    ) -> bool {
        let Some((node_id, property)) = self
            .Running()
            .find(|(_, _, running)| running.effect_id == id)
            .map(|(node, key, _)| (node, key.clone()))
        else {
            return false;
        };
        let transitions = self.transitions.get_mut(&node_id).unwrap();
        let Some(mut running) = transitions.Take(&property) else {
            return false;
        };
        if transitions.IsEmpty() {
            self.transitions.remove(&node_id);
        }
        let local_time = running.LocalTime(now);
        let pending = running.Playback().Pending();
        running
            .object
            .Cancel(script, running.effect_id, pending, timeline_time);
        running.OnEventCondition(
            node_id,
            property.Name(),
            Phase::None,
            local_time,
            &mut output.events,
        );
        if !running.last_sample.is_empty() {
            output.document.push(DocumentMutation::ApplyStyleBatch(vec![
                AnimationStyleSample {
                    node_id,
                    effect_id: running.effect_id,
                    cascade_origin: AnimationCascadeOrigin::Transition,
                    declarations: Vec::new(),
                },
            ]));
        }
        true
    }

    /// One timeline update of every running transition at `now`: its sample
    /// joins the Transition cascade origin and its event conditions run. A
    /// transition in its after phase has no value (no forwards fill) and
    /// stays in CSSAnimations::transitions_ until its element's next
    /// transition update finishes it (FinishTransition,
    /// css_animations.cc:3064-3073), so a style change to the value it
    /// ended at starts nothing.
    fn Sample(
        &mut self,
        reason: TimingUpdateReason,
        now: f64,
        script: &mut ScriptAnimationSlot,
        timeline_time: Option<f64>,
        output: &mut AnimationOutput,
    ) -> TransitionSample {
        let mut result = TransitionSample::default();
        let mut samples = Vec::new();
        // AnimationTimeline::ServiceAnimations (animation_timeline.cc:118-142)
        // samples in composite order, independently of the order of updates.
        let mut animations = self.RunningMut().collect::<Vec<_>>();
        animations.stable_sort_by(|(a, p, left), (b, q, right)| {
            (a, left.generation, p.Name()).cmp(&(b, right.generation, q.Name()))
        });
        for (node_id, property, running) in animations {
            let property = property.Name();
            if reason == TimingUpdateReason::ForAnimationFrame {
                running.object.UpdateFinishHold(running.Playback(), now);
            }
            let local_time = running.LocalTime(now);
            let phase = running.Phase(local_time);
            let declarations = running
                .SampleValue(property, local_time)
                .map(|value| {
                    vec![CSSDeclaration {
                        property: property.to_owned(),
                        value,
                        important: false,
                    }]
                })
                .unwrap_or_default();
            if reason == TimingUpdateReason::ForAnimationFrame {
                result.in_effect_changed |=
                    (phase == Phase::After) != (running.previous_phase == Phase::After);
                running.OnEventCondition(node_id, property, phase, local_time, &mut output.events);
                // A transition script paused holds its value and needs no
                // frames (DocumentTimeline::ScheduleNextService).
                let playback = running.Playback();
                if phase != Phase::After && !playback.paused {
                    result.active = true;
                }
                // Animation::UpdateFinishedState for the CSSTransition
                // (animation.cc:2029-2133): its finished promise and finish
                // event.
                running.object.UpdateFinishedState(
                    script,
                    running.effect_id,
                    playback.Finished(now),
                    Some(local_time * 1000.0),
                    timeline_time,
                );
            }
            if declarations != running.last_sample {
                running.last_sample = declarations.clone();
                samples.push(AnimationStyleSample {
                    node_id,
                    effect_id: running.effect_id,
                    cascade_origin: AnimationCascadeOrigin::Transition,
                    declarations,
                });
            }
        }
        if !samples.is_empty() {
            output
                .document
                .push(DocumentMutation::ApplyStyleBatch(samples));
        }
        result
    }
}

/// Whether `from` and `to` have a smooth (non-discrete) interpolation for
/// `property` (InterpolationType::MaybeMergeSingles succeeding with a
/// non-discrete type, css_animations.cc:2630-2652). display,
/// content-visibility and overlay interpolate discretely
/// (CSSDisplayInterpolationType::IsDiscrete and friends).
fn CanInterpolate(property: &str, from: &str, to: &str) -> bool {
    if matches!(property, "display" | "content-visibility" | "overlay") {
        return false;
    }
    InterpolateValue(property, from, to, 0.5).is_some()
}
