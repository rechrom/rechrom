//! CSSAnimation and CSSTransition objects: the Animation half of the CSS
//! engine's animations and transitions, as script reads and drives it.
//!
//! cpp: third_party/blink/renderer/core/animation/css/css_animation.{h,cc},
//! css_transition.{h,cc}, core/animation/animation.cc (pinned
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15).
//!
//! Blink's CSSAnimation and CSSTransition are Animation subclasses that
//! CSSAnimations creates for each running CSS animation and transition; the
//! script object *is* the animation. Rechrom's CSS engine keeps its own
//! animation records (`RetainedCSSAnimation`, css_transitions'
//! `RunningTransition`), so each record carries the Animation state script
//! sees ([`CSSAnimationObjectState`]: the ready / finished promises, the
//! committed finish notification, CSSAnimation::ignore_css_play_state_ with
//! the play state script set, a script cancel) beside its start / hold
//! time. The record's effect id is the object's identity: stable while the
//! animation persists across style updates, new when CSSAnimations would
//! create a new CSSAnimation / CSSTransition.
//!
//! The promise transitions and the queued finish / cancel
//! AnimationPlaybackEvents are reported in the script animations' one
//! notification queue (`ScriptAnimationNotification`, keyed by this id), so
//! the WebAPI area settles and dispatches them as it does for script
//! animations. [`CSSAnimationObjects`] is the borrowed view the area reaches
//! through the Page's door ([`AnimationEngine::RunCSSAnimationObjects`]).
//!
//! Gaps (marked): pause() commits at once (no pending pause task), play()
//! resolves its start time at the next frame as a style-started animation
//! does; finish() on an animation paused by animation-play-state keeps it
//! paused at its end; the CSS timeline time is the last frame's (no
//! AnimationClock dynamic update between frames); CSS keyframe changes and
//! a moved animation-name replace the object (Blink keeps the CSSAnimation
//! and matches names across positions); setters (startTime, currentTime,
//! playbackRate, effect, timeline), reverse() and updatePlaybackRate() are
//! not supported for these objects.
#![allow(non_snake_case)]

use super::*;
use crate::css_transitions::CSSTransitionObject;
use crate::script_animation::{
    AnimationEventKind, AnimationPromiseKind, AnimationPromiseState, ComputedTimingAt, PromiseSlot,
    ScriptAnimationError, ScriptAnimationNotification, ScriptComputedTiming,
    ScriptFillMode, ScriptKeyframe, ScriptPlayState, ScriptStepPosition, ScriptTiming,
    ScriptTimingFunction,
};

/// Animation's TimeTolerance (animation.cc, one microsecond) in seconds.
const TIME_TOLERANCE_SECONDS: f64 = 0.000_001;

// ------------------------------------------------------------ state

/// The Animation state of one CSSAnimation / CSSTransition that is not its
/// timing: what Blink's Animation base class holds for script.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CSSAnimationObjectState {
    /// Animation::ready_promise_ / finished_promise_.
    pub(crate) ready: PromiseSlot,
    pub(crate) finished: PromiseSlot,
    /// Animation::committed_finish_notification_.
    pub(crate) committed_finish_notification: bool,
    /// CSSAnimation::ignore_css_play_state_ (css_animation.cc:45-57) with
    /// the play state script's play() / pause() left: once set, the
    /// animation-play-state of later style updates is ignored.
    pub(crate) play_state_override: Option<CSSPlayState>,
    /// Animation::cancel from script: the CSSAnimation stays in
    /// CSSAnimations::running_animations_ but is idle.
    pub(crate) cancelled: bool,
}

impl CSSAnimationObjectState {
    /// Animation::Paused for a CSS animation whose animation-play-state is
    /// `css_play_state`.
    pub(crate) fn IsPaused(&self, css_play_state: CSSPlayState) -> bool {
        self.play_state_override.unwrap_or(css_play_state) == CSSPlayState::Paused
    }

    fn Slot(&mut self, kind: AnimationPromiseKind) -> &mut PromiseSlot {
        match kind {
            AnimationPromiseKind::Ready => &mut self.ready,
            AnimationPromiseKind::Finished => &mut self.finished,
        }
    }

    /// Animation::ready / Animation::finished as script reads them: the
    /// promise is created on the first read, resolved at once when the
    /// animation is not pending (ready) or is finished (finished).
    fn ReadPromise(
        &mut self,
        kind: AnimationPromiseKind,
        pending: bool,
        finished: bool,
    ) -> (u64, AnimationPromiseState) {
        let slot = self.Slot(kind);
        if !slot.created {
            slot.created = true;
            slot.generation += 1;
            slot.state = AnimationPromiseState::Pending;
            let resolve = match kind {
                AnimationPromiseKind::Ready => !pending,
                AnimationPromiseKind::Finished => finished,
            };
            if resolve {
                slot.state = AnimationPromiseState::Resolved;
            }
        }
        (slot.generation, slot.state)
    }

    /// AnimationPromise::Resolve of a created, pending promise.
    fn ResolvePromise(&mut self, script: &mut ScriptAnimationSlot, id: u64, kind: AnimationPromiseKind) {
        let slot = self.Slot(kind);
        if !slot.created || slot.state != AnimationPromiseState::Pending {
            return;
        }
        slot.state = AnimationPromiseState::Resolved;
        let generation = slot.generation;
        script.Notify(ScriptAnimationNotification::SettlePromise {
            animation: id,
            promise: kind,
            generation,
            resolved: true,
        });
    }

    /// AnimationPromise::Reset: a new pending promise on the next read.
    fn ResetPromise(&mut self, kind: AnimationPromiseKind) {
        let slot = self.Slot(kind);
        if slot.created {
            slot.generation += 1;
            slot.state = AnimationPromiseState::Pending;
        }
    }

    /// Animation::RejectAndResetPromise: reject with an AbortError, then
    /// reset.
    fn RejectAndResetPromise(
        &mut self,
        script: &mut ScriptAnimationSlot,
        id: u64,
        kind: AnimationPromiseKind,
    ) {
        let slot = self.Slot(kind);
        if !slot.created {
            return;
        }
        let generation = slot.generation;
        slot.generation += 1;
        slot.state = AnimationPromiseState::Pending;
        script.Notify(ScriptAnimationNotification::SettlePromise {
            animation: id,
            promise: kind,
            generation,
            resolved: false,
        });
    }

    /// Animation::CommitPendingPlay -> ResolvePromiseMaybeAsync(ready)
    /// (animation.cc:1086-1145): the pending play committed.
    pub(crate) fn ResolveReady(&mut self, script: &mut ScriptAnimationSlot, id: u64) {
        self.ResolvePromise(script, id, AnimationPromiseKind::Ready);
    }

    /// Animation::cancel (animation.cc:3388-3434) of an animation that is
    /// not idle, whether script or a style update (CSSAnimations::
    /// MaybeApplyPendingUpdate) cancels it: ResetPendingTasks rejects the
    /// ready promise of a pending play, the finished promise rejects (or
    /// resets once resolved) and the cancel AnimationPlaybackEvent queues.
    pub(crate) fn Cancel(
        &mut self,
        script: &mut ScriptAnimationSlot,
        id: u64,
        pending: bool,
        timeline_time: Option<f64>,
    ) {
        if self.cancelled {
            return;
        }
        if pending {
            self.RejectAndResetPromise(script, id, AnimationPromiseKind::Ready);
        }
        if self.finished.created {
            if self.finished.state == AnimationPromiseState::Pending {
                self.RejectAndResetPromise(script, id, AnimationPromiseKind::Finished);
            } else {
                self.ResetPromise(AnimationPromiseKind::Finished);
            }
        }
        self.committed_finish_notification = false;
        script.Notify(ScriptAnimationNotification::QueueEvent {
            animation: id,
            kind: AnimationEventKind::Cancel,
            current_time: None,
            timeline_time,
        });
    }

    /// Animation::UpdateFinishedState's notification half
    /// (animation.cc:2029-2133) with CommitFinishNotification
    /// (animation.cc:2168-2190) run synchronously: a finished animation
    /// resolves its finished promise and queues the finish
    /// AnimationPlaybackEvent once; one that is no longer finished gets a
    /// new finished promise.
    pub(crate) fn UpdateFinishedState(
        &mut self,
        script: &mut ScriptAnimationSlot,
        id: u64,
        finished: bool,
        current_time: Option<f64>,
        timeline_time: Option<f64>,
    ) {
        if finished {
            if self.committed_finish_notification {
                return;
            }
            self.ResolvePromise(script, id, AnimationPromiseKind::Finished);
            // QueueFinishedEvent (animation.cc:3331-3340).
            script.Notify(ScriptAnimationNotification::QueueEvent {
                animation: id,
                kind: AnimationEventKind::Finish,
                current_time,
                timeline_time,
            });
            self.committed_finish_notification = true;
        } else {
            self.committed_finish_notification = false;
            if self.finished.created && self.finished.state == AnimationPromiseState::Resolved {
                self.ResetPromise(AnimationPromiseKind::Finished);
            }
        }
    }
}

/// The Animation timing of one CSS animation or transition on the CSS
/// timeline (seconds): start time, hold time, paused, idle and the
/// effect's end.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CSSAnimationPlayback {
    pub(crate) start_time: Option<f64>,
    pub(crate) hold_time: f64,
    pub(crate) paused: bool,
    pub(crate) cancelled: bool,
    /// AnimationEffect's end time: delay plus active duration, at least 0.
    pub(crate) effect_end: f64,
}

impl CSSAnimationPlayback {
    /// Animation::CurrentTimeInternal (animation.cc:696-698): the hold time
    /// while the play is pending or paused, else the timeline time since
    /// the start time.
    pub(crate) fn LocalTime(&self, now: f64) -> f64 {
        match self.start_time {
            Some(start) if !self.paused => now - start,
            _ => self.hold_time,
        }
    }

    /// Animation::pending: a pending play task.
    pub(crate) fn Pending(&self) -> bool {
        !self.cancelled && !self.paused && self.start_time.is_none()
    }

    /// Animation::Limited (animation.cc:467-476) of a running animation at
    /// rate 1: its current time reached the effect end.
    pub(crate) fn Finished(&self, now: f64) -> bool {
        !self.cancelled
            && !self.paused
            && self.LocalTime(now) >= self.effect_end - TIME_TOLERANCE_SECONDS
    }

    /// Animation::CalculateAnimationPlayState (animation.cc:1557-1586).
    pub(crate) fn PlayState(&self, now: f64) -> ScriptPlayState {
        if self.cancelled {
            ScriptPlayState::Idle
        } else if self.paused {
            ScriptPlayState::Paused
        } else if self.Finished(now) {
            ScriptPlayState::Finished
        } else {
            ScriptPlayState::Running
        }
    }

    /// Animation::currentTime in milliseconds (null while idle).
    fn CurrentTimeMs(&self, now: f64) -> Option<f64> {
        (!self.cancelled).then(|| self.LocalTime(now) * 1000.0)
    }
}

/// The mutable Animation timing of one CSS animation or transition, for
/// one script operation.
pub(crate) struct CSSPlaybackMut<'a> {
    pub(crate) start_time: &'a mut Option<f64>,
    pub(crate) hold_time: &'a mut f64,
    pub(crate) object: &'a mut CSSAnimationObjectState,
    /// The animation-play-state of the CSS animation (running for a
    /// transition).
    pub(crate) css_play_state: CSSPlayState,
    pub(crate) effect_end: f64,
}

impl CSSPlaybackMut<'_> {
    fn View(&self) -> CSSAnimationPlayback {
        CSSAnimationPlayback {
            start_time: *self.start_time,
            hold_time: *self.hold_time,
            paused: self.object.IsPaused(self.css_play_state),
            cancelled: self.object.cancelled,
            effect_end: self.effect_end,
        }
    }

    /// Animation::ready / finished read.
    fn ReadPromise(&mut self, kind: AnimationPromiseKind, now: f64) -> (u64, AnimationPromiseState) {
        let view = self.View();
        self.object.ReadPromise(kind, view.Pending(), view.Finished(now))
    }

    /// CSSAnimation::pause (css_animation.cc:45-50) -> Animation::pause
    /// (animation.cc:1629-1717): the hold time is the current time (0 for
    /// an idle animation) and ignore_css_play_state_ is set. Gap: the pause
    /// task commits at once (Blink waits for the next frame), so the ready
    /// promise resolves now.
    fn Pause(&mut self, script: &mut ScriptAnimationSlot, id: u64, now: f64) {
        let view = self.View();
        self.object.play_state_override = Some(CSSPlayState::Paused);
        if view.paused && !view.cancelled {
            return;
        }
        *self.hold_time = if view.cancelled { 0.0 } else { view.LocalTime(now) };
        *self.start_time = None;
        self.object.cancelled = false;
        if !view.Pending() {
            self.object.ResetPromise(AnimationPromiseKind::Ready);
        }
        self.object.ResolveReady(script, id);
    }

    /// CSSAnimation::play (css_animation.cc:52-57) -> Animation::play
    /// (PlayInternal with auto-rewind, animation.cc:1734-1937): a finished
    /// or idle animation rewinds to 0; the play is pending until the next
    /// frame commits its start time (the CSS engine's
    /// ResolvePendingStartTimes, PendingAnimations::Update).
    fn Play(&mut self, now: f64) {
        let view = self.View();
        self.object.play_state_override = Some(CSSPlayState::Running);
        let current = (!view.cancelled).then(|| view.LocalTime(now));
        let rewind = current.is_none_or(|time| time < 0.0 || time >= self.effect_end);
        if !rewind && !view.paused {
            // Running (or already pending): nothing to do.
            return;
        }
        *self.hold_time = if rewind { 0.0 } else { view.hold_time };
        *self.start_time = None;
        self.object.cancelled = false;
        self.object.committed_finish_notification = false;
        if !view.Pending() {
            self.object.ResetPromise(AnimationPromiseKind::Ready);
        }
    }

    /// Animation::finish (animation.cc:1983-2027): the current time becomes
    /// the effect end; a pending play commits. Gap: an animation paused by
    /// animation-play-state stays paused at its end.
    fn Finish(&mut self, script: &mut ScriptAnimationSlot, id: u64, now: f64) -> Result<(), ScriptAnimationError> {
        if self.effect_end.is_infinite() {
            return Err(ScriptAnimationError::InvalidState(
                "Cannot finish Animation with an infinite target effect end.",
            ));
        }
        let view = self.View();
        self.object.cancelled = false;
        *self.hold_time = self.effect_end;
        if view.paused {
            *self.start_time = None;
        } else {
            *self.start_time = Some(now - self.effect_end);
            if view.Pending() {
                self.object.ResolveReady(script, id);
            }
        }
        Ok(())
    }
}

// ------------------------------------------------------------ the CSS
// animation record

impl RetainedCSSAnimation {
    /// The Animation timing of this CSSAnimation.
    pub(crate) fn Playback(&self) -> CSSAnimationPlayback {
        CSSAnimationPlayback {
            start_time: self.start_time,
            hold_time: self.hold_time,
            paused: self.IsPaused(),
            cancelled: self.object.cancelled,
            effect_end: self.EffectEnd(),
        }
    }

    /// Animation::Paused: animation-play-state, unless script's play() /
    /// pause() set CSSAnimation::ignore_css_play_state_.
    pub(crate) fn IsPaused(&self) -> bool {
        self.object.IsPaused(self.definition.timing.play_state)
    }

    /// AnimationEffect's end time (no end delay for CSS animations).
    pub(crate) fn EffectEnd(&self) -> f64 {
        let timing = &self.definition.timing;
        (timing.delay + ActiveDuration(timing)).max(0.0)
    }

    fn PlaybackMut(&mut self) -> CSSPlaybackMut<'_> {
        let effect_end = self.EffectEnd();
        CSSPlaybackMut {
            start_time: &mut self.start_time,
            hold_time: &mut self.hold_time,
            object: &mut self.object,
            css_play_state: self.definition.timing.play_state,
            effect_end,
        }
    }
}

// ------------------------------------------------------------ timing
// values

/// The keyframe / effect easing of a CSS timing function.
fn ScriptEasing(function: &CSSTimingFunction) -> ScriptTimingFunction {
    match function {
        CSSTimingFunction::Linear => ScriptTimingFunction::Linear(Vec::new()),
        CSSTimingFunction::CubicBezier([x1, y1, x2, y2]) => {
            // CubicBezierTimingFunction::EaseType: the keyword presets.
            const PRESETS: [(&str, [f64; 4]); 4] = [
                ("ease", [0.25, 0.1, 0.25, 1.0]),
                ("ease-in", [0.42, 0.0, 1.0, 1.0]),
                ("ease-out", [0.0, 0.0, 0.58, 1.0]),
                ("ease-in-out", [0.42, 0.0, 0.58, 1.0]),
            ];
            let preset = PRESETS
                .iter()
                .find(|(_, points)| *points == [*x1, *y1, *x2, *y2])
                .map(|(name, _)| *name);
            ScriptTimingFunction::CubicBezier {
                x1: *x1,
                y1: *y1,
                x2: *x2,
                y2: *y2,
                preset,
            }
        }
        CSSTimingFunction::Steps {
            count,
            jump_at_start,
        } => ScriptTimingFunction::Steps {
            count: *count,
            position: if *jump_at_start {
                ScriptStepPosition::Start
            } else {
                ScriptStepPosition::End
            },
        },
    }
}

/// The CSSAnimation's effect timing (CSSAnimationData::ConvertToTiming,
/// css_animations.cc:1887-1893): the animation-timing-function moves to the
/// keyframes, the effect's own easing is linear.
fn AnimationTiming(timing: &CSSAnimationTiming) -> ScriptTiming {
    ScriptTiming {
        start_delay: timing.delay * 1000.0,
        end_delay: 0.0,
        fill_mode: match timing.fill {
            CSSFillMode::None => ScriptFillMode::None,
            CSSFillMode::Forwards => ScriptFillMode::Forwards,
            CSSFillMode::Backwards => ScriptFillMode::Backwards,
            CSSFillMode::Both => ScriptFillMode::Both,
        },
        iteration_start: 0.0,
        iteration_count: timing.iterations,
        iteration_duration: Some(timing.duration.max(0.0) * 1000.0),
        direction: timing.direction,
        timing_function: ScriptTimingFunction::default(),
    }
}

/// The CSSTransition's effect timing (CSSTransitionData::ConvertToTiming,
/// css_transition_data.cc:24-30): backwards fill, the transition's easing.
fn TransitionTiming(timing: &CSSTransitionTiming) -> ScriptTiming {
    ScriptTiming {
        start_delay: timing.delay * 1000.0,
        end_delay: 0.0,
        fill_mode: ScriptFillMode::Backwards,
        iteration_start: 0.0,
        iteration_count: 1.0,
        iteration_duration: Some(timing.duration.max(0.0) * 1000.0),
        direction: CSSPlaybackDirection::Normal,
        timing_function: ScriptEasing(&timing.easing),
    }
}

// ------------------------------------------------------------ the view

/// What a CSS animation object is.
#[derive(Clone, Debug, PartialEq)]
pub enum CSSAnimationObjectKind {
    /// CSSAnimation: its animation-name and position in the element's
    /// animation-name list (CSSAnimation::AnimationIndex).
    Animation {
        animation_name: String,
        animation_index: u32,
    },
    /// CSSTransition: its transition property and transition generation.
    Transition {
        transition_property: String,
        transition_generation: u64,
    },
}

/// One CSSAnimation / CSSTransition of the Document.
#[derive(Clone, Debug, PartialEq)]
pub struct CSSAnimationObjectInfo {
    /// The object's identity (its effect id).
    pub id: u64,
    /// CSSAnimation::OwningElement / CSSTransition::OwningElement: the
    /// element node (its effect's target).
    pub owning_element: u64,
    pub kind: CSSAnimationObjectKind,
    /// Animation::IsRelevant: its effect is current or in effect (what
    /// getAnimations lists).
    pub relevant: bool,
}

enum Found<'b> {
    Animation(&'b RetainedCSSAnimation),
    Transition(CSSTransitionObject),
}

/// The Document's CSSAnimation / CSSTransition objects, lent for one
/// script operation by [`AnimationEngine::RunCSSAnimationObjects`]. Times
/// are milliseconds on the document timeline.
pub struct CSSAnimationObjects<'a> {
    engine: &'a mut CSSAnimationState,
    script: &'a mut ScriptAnimationSlot,
    changed: bool,
    output: AnimationOutput,
}

impl CSSAnimationObjects<'_> {
    fn Now(&self) -> f64 {
        self.engine.css_time
    }

    fn Find(&self, id: u64) -> Option<Found<'_>> {
        if let Some(effect) = self
            .engine
            .css_animations
            .values()
            .find(|effect| effect.effect_id == id)
        {
            return Some(Found::Animation(effect));
        }
        self.engine.transitions.Find(id).map(Found::Transition)
    }

    fn Playback(&self, id: u64) -> Option<CSSAnimationPlayback> {
        Some(match self.Find(id)? {
            Found::Animation(effect) => effect.Playback(),
            Found::Transition(transition) => transition.playback,
        })
    }

    fn TimingOf(found: &Found<'_>) -> ScriptTiming {
        match found {
            Found::Animation(effect) => AnimationTiming(&effect.definition.timing),
            Found::Transition(transition) => TransitionTiming(&transition.timing),
        }
    }

    fn InfoOf(&self, found: &Found<'_>) -> CSSAnimationObjectInfo {
        let now = self.Now();
        let (id, owning_element, kind, playback) = match found {
            Found::Animation(effect) => (
                effect.effect_id,
                effect.definition.key.node_id,
                CSSAnimationObjectKind::Animation {
                    animation_name: effect.definition.name.clone(),
                    animation_index: effect.definition.key.list_index,
                },
                effect.Playback(),
            ),
            Found::Transition(transition) => (
                transition.id,
                transition.node_id,
                CSSAnimationObjectKind::Transition {
                    transition_property: transition.property.clone(),
                    transition_generation: transition.generation,
                },
                transition.playback,
            ),
        };
        let (_, relevant) = ComputedTimingAt(&Self::TimingOf(found), playback.CurrentTimeMs(now));
        CSSAnimationObjectInfo {
            id,
            owning_element,
            kind,
            relevant,
        }
    }

    /// The Document's CSS animation objects in CSSAnimations composite
    /// order (Animation::HasLowerCompositeOrdering, animation.cc:923-1015):
    /// the transitions, then the animations, each by owning element node,
    /// then transition generation and property / animation-name position.
    /// The caller orders the owning elements by tree order.
    pub fn Objects(&self) -> Vec<CSSAnimationObjectInfo> {
        let transitions = self.engine.transitions.Objects();
        let mut objects = transitions
            .into_iter()
            .map(|transition| self.InfoOf(&Found::Transition(transition)))
            .collect::<Vec<_>>();
        objects.extend(
            self.engine
                .css_animations
                .values()
                .map(|effect| self.InfoOf(&Found::Animation(effect))),
        );
        objects
    }

    /// The object `id`, while the CSS engine still runs it.
    pub fn Info(&self, id: u64) -> Option<CSSAnimationObjectInfo> {
        let found = self.Find(id)?;
        Some(self.InfoOf(&found))
    }

    /// Animation::playState (idle once the CSS engine dropped the object).
    pub fn PlayState(&self, id: u64) -> ScriptPlayState {
        self.Playback(id)
            .map_or(ScriptPlayState::Idle, |playback| playback.PlayState(self.Now()))
    }

    /// Animation::pending.
    pub fn Pending(&self, id: u64) -> bool {
        self.Playback(id).is_some_and(|playback| playback.Pending())
    }

    /// Animation::currentTime (milliseconds).
    pub fn CurrentTime(&self, id: u64) -> Option<f64> {
        self.Playback(id)?.CurrentTimeMs(self.Now())
    }

    /// Animation::startTime (milliseconds on the document timeline): null
    /// while idle, paused or pending.
    pub fn StartTime(&self, id: u64) -> Option<f64> {
        let playback = self.Playback(id)?;
        if playback.cancelled || playback.paused {
            return None;
        }
        Some(playback.start_time? * 1000.0 + self.engine.CSSTimelineOffset())
    }

    /// AnimationEffect::getTiming of the object's effect.
    pub fn Timing(&self, id: u64) -> Option<ScriptTiming> {
        let found = self.Find(id)?;
        Some(Self::TimingOf(&found))
    }

    /// AnimationEffect::getComputedTiming of the object's effect.
    pub fn ComputedTiming(&self, id: u64) -> Option<ScriptComputedTiming> {
        let found = self.Find(id)?;
        let playback = match &found {
            Found::Animation(effect) => effect.Playback(),
            Found::Transition(transition) => transition.playback,
        };
        let (computed, _) = ComputedTimingAt(&Self::TimingOf(&found), playback.CurrentTimeMs(self.Now()));
        Some(computed)
    }

    /// KeyframeEffect::getKeyframes of the object's effect: the @keyframes
    /// rule's keyframes eased by animation-timing-function
    /// (css_animations.cc:415-461), or the transition's from / to pair.
    pub fn Keyframes(&self, id: u64) -> Option<Vec<ScriptKeyframe>> {
        Some(match self.Find(id)? {
            Found::Animation(effect) => {
                let easing = ScriptEasing(&effect.definition.timing.easing);
                effect
                    .definition
                    .keyframes
                    .iter()
                    .map(|keyframe| ScriptKeyframe {
                        offset: Some(keyframe.offset),
                        easing: easing.clone(),
                        composite: None,
                        properties: keyframe
                            .declarations
                            .iter()
                            .map(|declaration| (declaration.property.clone(), declaration.value.clone()))
                            .collect(),
                        declarations: keyframe.declarations.clone(),
                    })
                    .collect()
            }
            Found::Transition(transition) => [(0.0, transition.from), (1.0, transition.to)]
                .into_iter()
                .map(|(offset, value)| ScriptKeyframe {
                    offset: Some(offset),
                    easing: ScriptTimingFunction::default(),
                    composite: None,
                    properties: vec![(transition.property.clone(), value.clone())],
                    declarations: vec![CSSDeclaration {
                        property: transition.property.clone(),
                        value,
                        important: false,
                    }],
                })
                .collect(),
        })
    }

    /// Run `operation` on the Animation timing of object `id`.
    fn WithPlayback<R>(&mut self, id: u64, operation: impl FnOnce(CSSPlaybackMut<'_>) -> R) -> Option<R> {
        let engine = &mut *self.engine;
        if let Some(effect) = engine
            .css_animations
            .values_mut()
            .find(|effect| effect.effect_id == id)
        {
            return Some(operation(effect.PlaybackMut()));
        }
        engine.transitions.WithPlayback(id, operation)
    }

    /// Animation::ready / finished: (generation, state) of the property's
    /// current promise; None once the CSS engine dropped the object.
    pub fn ReadPromise(&mut self, id: u64, kind: AnimationPromiseKind) -> Option<(u64, AnimationPromiseState)> {
        let now = self.Now();
        self.WithPlayback(id, |mut playback| playback.ReadPromise(kind, now))
    }

    /// A script operation changed object `id`: its compositor model is
    /// replaced (Animation::UpdateCompositorAnimation...) and the CSS
    /// effects sample again when the operation ends.
    fn Changed(&mut self, id: u64) {
        self.changed = true;
        if let Some(effect) = self
            .engine
            .css_animations
            .values_mut()
            .find(|effect| effect.effect_id == id)
        {
            effect.compositor_generation = effect.compositor_generation.wrapping_add(1).max(1);
        }
    }

    /// Animation::pause on the object.
    pub fn Pause(&mut self, id: u64) -> Result<(), ScriptAnimationError> {
        let now = self.Now();
        let engine = &mut *self.engine;
        let script = &mut *self.script;
        let done = if let Some(effect) = engine
            .css_animations
            .values_mut()
            .find(|effect| effect.effect_id == id)
        {
            effect.PlaybackMut().Pause(script, id, now);
            true
        } else {
            engine
                .transitions
                .WithPlayback(id, |mut playback| playback.Pause(script, id, now))
                .is_some()
        };
        if !done {
            return Err(ScriptAnimationError::UnknownObject);
        }
        self.Changed(id);
        Ok(())
    }

    /// Animation::play on the object.
    pub fn Play(&mut self, id: u64) -> Result<(), ScriptAnimationError> {
        let now = self.Now();
        self.WithPlayback(id, |mut playback| playback.Play(now))
            .ok_or(ScriptAnimationError::UnknownObject)?;
        self.Changed(id);
        Ok(())
    }

    /// Animation::finish on the object.
    pub fn Finish(&mut self, id: u64) -> Result<(), ScriptAnimationError> {
        let now = self.Now();
        let engine = &mut *self.engine;
        let script = &mut *self.script;
        let result = if let Some(effect) = engine
            .css_animations
            .values_mut()
            .find(|effect| effect.effect_id == id)
        {
            effect.PlaybackMut().Finish(script, id, now)
        } else {
            engine
                .transitions
                .WithPlayback(id, |mut playback| playback.Finish(script, id, now))
                .ok_or(ScriptAnimationError::UnknownObject)?
        };
        result?;
        self.Changed(id);
        Ok(())
    }

    /// Animation::cancel on the object (animation.cc:3388-3434): a
    /// CSSAnimation becomes idle and leaves the cascade but stays in the
    /// element's CSS animations until its animation-name changes; a
    /// CSSTransition leaves CSSAnimations::transitions_.
    pub fn Cancel(&mut self, id: u64) -> Result<(), ScriptAnimationError> {
        let now = self.Now();
        let timeline_time = self.engine.CSSTimelineTime();
        let engine = &mut *self.engine;
        let script = &mut *self.script;
        if let Some(effect) = engine
            .css_animations
            .values_mut()
            .find(|effect| effect.effect_id == id)
        {
            let playback = effect.Playback();
            if playback.cancelled {
                return Ok(());
            }
            effect.object.Cancel(script, id, playback.Pending(), timeline_time);
            // The cancel reaches the AnimationEventDelegate with the null
            // phase: animationcancel unless it had finished.
            let local_time = playback.LocalTime(now);
            OnAnimationEventCondition(effect, Phase::None, None, local_time, &mut self.output.events);
            effect.object.cancelled = true;
            effect.start_time = None;
            effect.hold_time = 0.0;
        } else if !engine
            .transitions
            .CancelFromScript(id, now, script, timeline_time, &mut self.output)
        {
            return Ok(());
        }
        self.Changed(id);
        Ok(())
    }
}

impl CSSAnimationState {
    /// The document timeline's time of the CSS timeline's zero
    /// (milliseconds): the CSS engine counts from its first frame, the
    /// document timeline from the time origin.
    pub(crate) fn CSSTimelineOffset(&self) -> f64 {
        self.css_timeline_offset.unwrap_or(0.0)
    }

    /// The document timeline's current time (milliseconds) at the CSS
    /// engine's last frame, once a frame ran.
    pub(crate) fn CSSTimelineTime(&self) -> Option<f64> {
        self.css_timeline_origin
            .map(|_| self.css_time * 1000.0 + self.CSSTimelineOffset())
    }
}

impl AnimationEngine {
    /// Run one script operation on the Document's CSSAnimation /
    /// CSSTransition objects. A changed object's effect samples again; the
    /// output carries its style, events and the frame that commits a
    /// pending play. The promise and event notifications stay queued for
    /// [`crate::script_animation::ScriptAnimations::TakeNotifications`].
    pub fn RunCSSAnimationObjects(
        &mut self,
        operation: &mut dyn FnMut(&mut CSSAnimationObjects<'_>),
    ) -> AnimationOutput {
        let Some(engine) = self.css.first_mut() else {
            return AnimationOutput::default();
        };
        let mut objects = CSSAnimationObjects {
            engine,
            script: &mut self.script,
            changed: false,
            output: AnimationOutput::default(),
        };
        operation(&mut objects);
        let CSSAnimationObjects { changed, output: mut result, .. } = objects;
        if !changed {
            return result;
        }
        result.Merge(self.SampleCSSAnimations());
        let mut transition_output = AnimationOutput::default();
        let css = self.css.first_mut().unwrap();
        let timeline_time = css.CSSTimelineTime();
        if css
            .transitions
            .Sample(css.css_time, &mut self.script, timeline_time, &mut transition_output)
        {
            transition_output
                .effects
                .push(AnimationEffect::RequestBeginFrame);
        }
        self.RecordTransitionSamples(&mut transition_output);
        result.Merge(transition_output);
        // The frame that commits a pending play and dispatches the queued
        // notifications.
        result.effects.push(AnimationEffect::RequestBeginFrame);
        result
    }
}
