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

use foundation::StableSort;
use super::*;
use crate::css_animation_objects::{CSSAnimationObjectState, CSSAnimationPlayback, CSSPlaybackMut};
use crate::ScriptAnimationSlot;

/// The timing CSSTransitionData::ConvertToTiming gives one transition-list
/// entry: delay and duration in seconds, and the easing.
#[derive(Clone, Debug, PartialEq)]
pub struct CSSTransitionTiming {
    pub delay: f64,
    pub duration: f64,
    pub easing: CSSTimingFunction,
}

/// One property of CSSAnimations::CalculateTransitionUpdateForPropertyHandle
/// whose before-change and after-change computed values differ.
#[derive(Clone, Debug, PartialEq)]
pub struct CSSTransitionPropertyUpdate {
    /// The physical longhand (or custom property) name: PropertyHandle.
    pub property: String,
    /// The property's computed value in the before-change style, without
    /// running transitions (the old style's base computed style).
    pub before: String,
    /// The property's computed value in the after-change style.
    pub after: String,
    /// The transition-list entry's timing; `None` when the element has no
    /// CSSTransitionData ("transition: all 0s"), which cancels a running
    /// transition but starts none (css_animations.cc:2607-2611).
    pub timing: Option<CSSTransitionTiming>,
    /// transition-behavior: allow-discrete.
    pub allow_discrete: bool,
}

/// One element's part of the CSSAnimationUpdate's transition half, computed
/// by Style's CSSAnimations::CalculateTransitionUpdate.
#[derive(Clone, Debug, PartialEq)]
pub struct ElementCSSTransitionUpdate {
    pub node_id: u64,
    /// The changed properties, in transition-property order (a later entry
    /// for the same property wins).
    pub properties: Vec<CSSTransitionPropertyUpdate>,
    /// The properties the transition-property list names
    /// (css_animations.cc:3064-3073): a running transition of a property not
    /// in the list is cancelled. `None` when an entry was `all` (or the
    /// update could not compute the list), which cancels nothing.
    pub listed_properties: Option<Vec<String>>,
}

/// Timing::Phase (core/animation/timing.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    None,
    Before,
    Active,
    After,
}

/// TimingCalculations::CalculatePhase (timing_calculations.h) for one
/// iteration-sequence of `active_duration` starting after `delay`, with no
/// end delay: before / active / after by the local time.
pub(crate) fn CalculatePhase(local_time: f64, delay: f64, active_duration: f64) -> Phase {
    let end_time = (delay + active_duration).max(0.0);
    let before_active_boundary = delay.min(end_time).max(0.0);
    let active_after_boundary = (delay + active_duration).min(end_time).max(0.0);
    if local_time < before_active_boundary {
        Phase::Before
    } else if local_time >= active_after_boundary {
        Phase::After
    } else {
        Phase::Active
    }
}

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
        } else if current_phase == Phase::Before
            && matches!(previous, Phase::Active | Phase::After)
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
pub(crate) struct CSSTransitions {
    transitions: BTreeMap<(u64, String), RunningTransition>,
    /// DocumentAnimations::transition_generation_: advanced by each style
    /// update that starts transitions.
    generation: u64,
}

/// One CSSTransition as its script object reads it.
pub(crate) struct CSSTransitionObject {
    pub(crate) id: u64,
    pub(crate) node_id: u64,
    pub(crate) property: String,
    pub(crate) generation: u64,
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) timing: CSSTransitionTiming,
    pub(crate) playback: CSSAnimationPlayback,
}

/// CSSAnimationUpdate::NewTransition (css_animation_update.h).
struct NewTransition {
    from: String,
    to: String,
    reversing_adjusted_start_value: String,
    reversing_shortening_factor: f64,
    timing: CSSTransitionTiming,
}

impl CSSTransitions {
    pub(super) fn ImageSamples(&self) -> impl Iterator<Item = (u64, &[CSSDeclaration])> {
        self.transitions
            .iter()
            .filter(|(_, transition)| !transition.last_sample.is_empty())
            .map(|((node, _), transition)| (*node, transition.last_sample.as_slice()))
    }

    /// The transition half of CSSAnimations::CalculateTransitionUpdate that
    /// reads the running transitions, then MaybeApplyPendingUpdate, for one
    /// style update's elements. `now` is the document timeline time in
    /// seconds. A new transition starts at `now` when the style update runs
    /// inside the rendering update of the frame `now` belongs to (that
    /// frame's PendingAnimations::Update starts it); otherwise (a style
    /// update forced between frames) its play stays pending until the next
    /// frame's timeline time (`ResolvePendingStartTimes`).
    pub(crate) fn ApplyUpdate(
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
        let mut generation = None;
        let mut cancelled_count = 0usize;
        for element in elements {
            let node_id = element.node_id;
            let mut cancelled = BTreeSet::<String>::new();
            let mut new_transitions = BTreeMap::<String, NewTransition>::new();
            for entry in element.properties {
                let key = (node_id, entry.property.clone());
                let running = self.transitions.get(&key);
                // css_animations.cc:2589-2605: a running transition that
                // already ends at the after-change value continues.
                if let Some(running) = running {
                    if running.to == entry.after {
                        continue;
                    }
                    cancelled.insert(entry.property.clone());
                }
                // css_animations.cc:2607-2611.
                let Some(mut timing) = entry.timing else {
                    continue;
                };
                // CalculateBeforeChangeStyle (css_animations.cc:3079-3183):
                // the base value under the running transition sampled now.
                let before = running
                    .and_then(|running| {
                        running.SampleValue(&entry.property, running.LocalTime(now))
                    })
                    .unwrap_or_else(|| entry.before.clone());
                // css_animations.cc:2613-2618.
                if before == entry.after {
                    continue;
                }
                // css_animations.cc:2654-2664: no smooth interpolation and no
                // allow-discrete starts no transition.
                if !entry.allow_discrete && !CanInterpolate(&entry.property, &before, &entry.after)
                {
                    new_transitions.remove(&entry.property);
                    continue;
                }
                // css_animations.cc:2735-2747.
                if timing.delay + timing.duration <= 0.0 {
                    new_transitions.remove(&entry.property);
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
                new_transitions.insert(
                    entry.property,
                    NewTransition {
                        from: before,
                        to: entry.after,
                        reversing_adjusted_start_value,
                        reversing_shortening_factor,
                        timing,
                    },
                );
            }
            // css_animations.cc:3064-3073: running transitions of properties
            // the transition-property list no longer names are cancelled.
            // A listed running transition that is inactive (its after phase)
            // finishes (css_animations.cc:3070-3072).
            let mut finished = Vec::new();
            for ((key_node, property), running) in &self.transitions {
                if *key_node != node_id {
                    continue;
                }
                let listed = element
                    .listed_properties
                    .as_ref()
                    .is_none_or(|listed| listed.iter().any(|name| name == property));
                if !listed {
                    cancelled.insert(property.clone());
                } else if running.Phase(running.LocalTime(now)) == Phase::After
                    && !cancelled.contains(property)
                {
                    finished.push(property.clone());
                }
            }
            for property in finished {
                self.transitions.remove(&(node_id, property));
            }
            // MaybeApplyPendingUpdate (css_animations.cc:2416-2439): the
            // cancelled transitions, with their transitioncancel event.
            for property in cancelled {
                if let Some(mut running) = self.transitions.remove(&(node_id, property.clone())) {
                    cancelled_count += 1;
                    let local_time = running.LocalTime(now);
                    // MaybeApplyPendingUpdate cancels the CSSTransition
                    // (Animation::cancel, css_animations.cc:2416-2439): its
                    // finished promise rejects and the cancel event queues.
                    let pending = running.Playback().Pending();
                    running.object.Cancel(script, running.effect_id, pending, timeline_time);
                    running.OnEventCondition(
                        node_id,
                        &property,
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
            // css_animations.cc:2461-2503: each new transition plays on the
            // document timeline from now.
            for (property, transition) in new_transitions {
                started += 1;
                let generation = *generation.get_or_insert_with(|| {
                    self.generation += 1;
                    self.generation
                });
                let effect_id = super::NextCSSEffectId();
                self.transitions.insert(
                    (node_id, property),
                    RunningTransition {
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
                    },
                );
            }
        }
        trace.set("started", started as f64);
        trace.set("cancelled", cancelled_count as f64);
    }

    /// PendingAnimations::Update (pending_animations.cc) for the transitions
    /// a style update between frames played: their start time is the
    /// timeline time `now` of the first frame that renders them.
    pub(crate) fn ResolvePendingStartTimes(&mut self, now: f64, script: &mut ScriptAnimationSlot) {
        for running in self.transitions.values_mut() {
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
    pub(crate) fn Objects(&self) -> Vec<CSSTransitionObject> {
        let mut objects = self
            .transitions
            .iter()
            .map(|((node_id, property), running)| Self::Object(*node_id, property, running))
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
    pub(crate) fn Find(&self, id: u64) -> Option<CSSTransitionObject> {
        self.transitions
            .iter()
            .find(|(_, running)| running.effect_id == id)
            .map(|((node_id, property), running)| Self::Object(*node_id, property, running))
    }

    fn Object(node_id: u64, property: &str, running: &RunningTransition) -> CSSTransitionObject {
        CSSTransitionObject {
            id: running.effect_id,
            node_id,
            property: property.to_owned(),
            generation: running.generation,
            from: running.from.clone(),
            to: running.to.clone(),
            timing: running.timing.clone(),
            playback: running.Playback(),
        }
    }

    /// The Animation state of the CSSTransition `id`, for one script
    /// operation (`css_animation_objects`).
    pub(crate) fn WithPlayback<R>(
        &mut self,
        id: u64,
        operation: impl FnOnce(CSSPlaybackMut<'_>) -> R,
    ) -> Option<R> {
        let running = self
            .transitions
            .values_mut()
            .find(|running| running.effect_id == id)?;
        let effect_end = running.Playback().effect_end;
        Some(operation(CSSPlaybackMut {
            start_time: &mut running.start_time,
            hold_time: &mut running.hold_time,
            object: &mut running.object,
            css_play_state: CSSPlayState::Running,
            effect_end,
        }))
    }

    /// Animation::cancel from script on the CSSTransition `id`
    /// (animation.cc:3388-3434): the transition leaves
    /// CSSAnimations::transitions_ (its effect leaves the cascade) with its
    /// transitioncancel event, its finished promise rejects and the cancel
    /// event queues. Returns whether the transition existed.
    pub(crate) fn CancelFromScript(
        &mut self,
        id: u64,
        now: f64,
        script: &mut ScriptAnimationSlot,
        timeline_time: Option<f64>,
        output: &mut AnimationOutput,
    ) -> bool {
        let Some(key) = self
            .transitions
            .iter()
            .find(|(_, running)| running.effect_id == id)
            .map(|(key, _)| key.clone())
        else {
            return false;
        };
        let Some(mut running) = self.transitions.remove(&key) else {
            return false;
        };
        let (node_id, property) = key;
        let local_time = running.LocalTime(now);
        let pending = running.Playback().Pending();
        running.object.Cancel(script, running.effect_id, pending, timeline_time);
        running.OnEventCondition(node_id, &property, Phase::None, local_time, &mut output.events);
        if !running.last_sample.is_empty() {
            output.document.push(DocumentMutation::ApplyStyleBatch(vec![AnimationStyleSample {
                node_id,
                effect_id: running.effect_id,
                cascade_origin: AnimationCascadeOrigin::Transition,
                declarations: Vec::new(),
            }]));
        }
        true
    }

    /// One timeline update of every running transition at `now`: its sample
    /// joins the Transition cascade origin and its event conditions run. A
    /// transition in its after phase has no value (no forwards fill) and
    /// stays in CSSAnimations::transitions_ until its element's next
    /// transition update finishes it (FinishTransition,
    /// css_animations.cc:3064-3073), so a style change to the value it
    /// ended at starts nothing. Returns whether a transition still needs
    /// animation frames.
    pub(crate) fn Sample(
        &mut self,
        now: f64,
        script: &mut ScriptAnimationSlot,
        timeline_time: Option<f64>,
        output: &mut AnimationOutput,
    ) -> bool {
        if self.transitions.is_empty() {
            return false;
        }
        let mut active = false;
        let mut samples = Vec::new();
        for ((node_id, property), running) in self.transitions.iter_mut() {
            let local_time = running.LocalTime(now);
            let phase = running.Phase(local_time);
            running.OnEventCondition(*node_id, property, phase, local_time, &mut output.events);
            let declarations = running
                .SampleValue(property, local_time)
                .map(|value| {
                    vec![CSSDeclaration {
                        property: property.clone(),
                        value,
                        important: false,
                    }]
                })
                .unwrap_or_default();
            // A transition script paused holds its value and needs no
            // frames (DocumentTimeline::ScheduleNextService).
            let playback = running.Playback();
            if phase != Phase::After && !playback.paused {
                active = true;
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
            if declarations != running.last_sample {
                running.last_sample = declarations.clone();
                samples.push(AnimationStyleSample {
                    node_id: *node_id,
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
        active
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
