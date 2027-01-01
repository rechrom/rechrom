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
//! sees (`CSSAnimationObjectState`: the ready / finished promises, the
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
//! through the Page's door (`ICSSAnimationEngine::RunCSSAnimationObjects`).
//!
//! Gaps (marked): pause() commits at once (no pending pause task), play()
//! resolves its start time at the next frame as a style-started animation
//! does; finish() on an animation paused by animation-play-state keeps it
//! paused at its end; the CSS timeline time is the last frame's (no
//! AnimationClock dynamic update between frames); moving animation-name
//! to a different list index replaces the object (Blink keeps the CSSAnimation
//! and matches names across positions); setters (startTime, currentTime,
//! playbackRate, effect, timeline), reverse() and updatePlaybackRate() are
//! not supported for these objects.
#![allow(non_snake_case)]

use crate::{
    engine::{CSSAnimationContext, CSSAnimationEngine, RetainedCSSAnimation},
    sampling::{ActiveDuration, OnAnimationEventCondition},
};
use animation_data::{interpolation::Phase, *};
use cssom::CSSDeclaration;
use playback::{CSSAnimationPlayback, CSSPlaybackMut};
use transitions::CSSTransitionObject;
use web_animations::{
    script_animation::{
        AnimationPromiseKind, AnimationPromiseState, ComputedTimingAt, ScriptAnimationError,
        ScriptComputedTiming, ScriptFillMode, ScriptKeyframe, ScriptPlayState, ScriptStepPosition,
        ScriptTiming, ScriptTimingFunction,
    },
    ScriptAnimationSlot,
};
// ------------------------------------------------------------ the CSS
// animation record

impl RetainedCSSAnimation {
    /// The Animation timing of this CSSAnimation.
    pub(crate) fn Playback(&self) -> CSSAnimationPlayback {
        CSSAnimationPlayback {
            start_time: self.start_time,
            hold_time: self.hold_time,
            finish_hold_time: self.object.finish_hold_time,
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
        let timing = self.Timing();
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
    Transition(CSSTransitionObject<'b>),
}

/// The Document's CSSAnimation / CSSTransition objects, lent for one
/// script operation by `ICSSAnimationEngine::RunCSSAnimationObjects`. Times
/// are milliseconds on the document timeline.
pub type CSSAnimationObjects<'a> = dyn CSSAnimationObjectAccess + 'a;

/// The Window borrows this view for one operation. Implementations can
/// serve the callbacks directly from their own retained animation records.
// Kept: webapi_animation observes CSS animation objects, impl in css_animations.
pub trait CSSAnimationObjectAccess {
    fn Objects(&self) -> Vec<CSSAnimationObjectInfo>;
    fn Info(&self, id: u64) -> Option<CSSAnimationObjectInfo>;
    fn PlayState(&self, id: u64) -> ScriptPlayState;
    fn Pending(&self, id: u64) -> bool;
    fn CurrentTime(&self, id: u64) -> Option<f64>;
    fn StartTime(&self, id: u64) -> Option<f64>;
    fn Timing(&self, id: u64) -> Option<ScriptTiming>;
    fn ComputedTiming(&self, id: u64) -> Option<ScriptComputedTiming>;
    fn Keyframes(&self, id: u64) -> Option<Vec<ScriptKeyframe>>;
    fn ReadPromise(
        &mut self,
        id: u64,
        kind: AnimationPromiseKind,
    ) -> Option<(u64, AnimationPromiseState)>;
    fn Pause(&mut self, id: u64) -> Result<(), ScriptAnimationError>;
    fn Play(&mut self, id: u64) -> Result<(), ScriptAnimationError>;
    fn Finish(&mut self, id: u64) -> Result<(), ScriptAnimationError>;
    fn Cancel(&mut self, id: u64) -> Result<(), ScriptAnimationError>;
}

struct RetainedObjects<'a> {
    engine: &'a mut CSSAnimationEngine,
    time: &'a DocumentTime,
    script: &'a mut ScriptAnimationSlot,
    changed: bool,
    output: AnimationOutput,
}

impl RetainedObjects<'_> {
    fn Now(&self) -> f64 {
        self.time.css_time
    }

    fn ObjectTime(&self, id: u64) -> f64 {
        match self.Find(id) {
            Some(Found::Animation(effect)) => effect.TimelineTime(self.Now()),
            _ => self.Now(),
        }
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
            Found::Transition(transition) => TransitionTiming(transition.timing),
        }
    }

    fn InfoOf(&self, found: &Found<'_>) -> CSSAnimationObjectInfo {
        let now = match found {
            Found::Animation(effect) => effect.TimelineTime(self.Now()),
            _ => self.Now(),
        };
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
                    transition_property: transition.property.to_owned(),
                    transition_generation: transition.generation,
                },
                transition.playback,
            ),
        };
        let (_, relevant) = ComputedTimingAt(&Self::TimingOf(found), playback.CurrentTimeMs(now));
        let relevant = relevant && !matches!(found, Found::Animation(e) if !e.HasActiveTimeline());
        CSSAnimationObjectInfo {
            id,
            owning_element,
            kind,
            relevant,
        }
    }

    /// Run `operation` on the Animation timing of object `id`.
    fn WithPlayback<R>(
        &mut self,
        id: u64,
        operation: impl FnOnce(CSSPlaybackMut<'_>, &mut ScriptAnimationSlot) -> R,
    ) -> Option<R> {
        let engine = &mut *self.engine;
        if let Some(effect) = engine
            .css_animations
            .values_mut()
            .find(|effect| effect.effect_id == id)
        {
            return Some(operation(effect.PlaybackMut(), self.script));
        }
        engine
            .transitions
            .PlaybackMut(id)
            .map(|playback| operation(playback, self.script))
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
        } else if let Some((_, snapshot)) = self
            .engine
            .transition_snapshots
            .iter_mut()
            .find(|(key, _)| key.effect_id == id)
        {
            snapshot.generation = snapshot.generation.wrapping_add(1).max(1);
        }
    }
}

impl CSSAnimationObjectAccess for RetainedObjects<'_> {
    /// The Document's CSS animation objects in CSSAnimations composite
    /// order (Animation::HasLowerCompositeOrdering, animation.cc:923-1015):
    /// the transitions, then the animations, each by owning element node,
    /// then transition generation and property / animation-name position.
    /// The caller orders the owning elements by tree order.
    fn Objects(&self) -> Vec<CSSAnimationObjectInfo> {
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
    fn Info(&self, id: u64) -> Option<CSSAnimationObjectInfo> {
        let found = self.Find(id)?;
        Some(self.InfoOf(&found))
    }

    /// Animation::playState (idle once the CSS engine dropped the object).
    fn PlayState(&self, id: u64) -> ScriptPlayState {
        self.Playback(id).map_or(ScriptPlayState::Idle, |playback| {
            playback.PlayState(self.ObjectTime(id))
        })
    }

    /// Animation::pending.
    fn Pending(&self, id: u64) -> bool {
        self.Playback(id).is_some_and(|playback| playback.Pending())
    }

    /// Animation::currentTime (milliseconds).
    fn CurrentTime(&self, id: u64) -> Option<f64> {
        self.Playback(id)?.CurrentTimeMs(self.ObjectTime(id))
    }

    /// Animation::startTime (milliseconds on the document timeline): null
    /// while idle, paused or pending.
    fn StartTime(&self, id: u64) -> Option<f64> {
        let playback = self.Playback(id)?;
        if playback.cancelled || playback.paused {
            return None;
        }
        Some(playback.start_time? * 1000.0 + self.time.CSSTimelineOffset())
    }

    /// AnimationEffect::getTiming of the object's effect.
    fn Timing(&self, id: u64) -> Option<ScriptTiming> {
        let found = self.Find(id)?;
        Some(Self::TimingOf(&found))
    }

    /// AnimationEffect::getComputedTiming of the object's effect.
    fn ComputedTiming(&self, id: u64) -> Option<ScriptComputedTiming> {
        let found = self.Find(id)?;
        let playback = match &found {
            Found::Animation(effect) => effect.Playback(),
            Found::Transition(transition) => transition.playback,
        };
        let (computed, _) =
            match &found {
                Found::Animation(effect) if !effect.HasDocumentTimeline() => ComputedTimingAt(
                    &AnimationTiming(effect.Timing()),
                    effect.scroll.as_ref().and_then(|s| playback.CurrentTimeMs(s.current_time)),
                ),
                _ => ComputedTimingAt(&Self::TimingOf(&found), playback.CurrentTimeMs(self.Now())),
            };
        Some(computed)
    }

    /// KeyframeEffect::getKeyframes of the object's effect: the @keyframes
    /// rule's keyframes eased by animation-timing-function
    /// (css_animations.cc:415-461), or the transition's from / to pair.
    fn Keyframes(&self, id: u64) -> Option<Vec<ScriptKeyframe>> {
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
                            .map(|declaration| {
                                (declaration.property.clone(), declaration.value.clone())
                            })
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
                    properties: vec![(transition.property.to_owned(), value.to_owned())],
                    declarations: vec![CSSDeclaration {
                        property: transition.property.to_owned(),
                        value: value.to_owned(),
                        important: false,
                    }],
                })
                .collect(),
        })
    }

    /// Animation::ready / finished: (generation, state) of the property's
    /// current promise; None once the CSS engine dropped the object.
    fn ReadPromise(
        &mut self,
        id: u64,
        kind: AnimationPromiseKind,
    ) -> Option<(u64, AnimationPromiseState)> {
        let now = self.ObjectTime(id);
        self.WithPlayback(id, |mut playback, _| playback.ReadPromise(kind, now))
    }

    /// Animation::pause on the object.
    fn Pause(&mut self, id: u64) -> Result<(), ScriptAnimationError> {
        let now = self.ObjectTime(id);
        self.WithPlayback(id, |mut playback, script| playback.Pause(script, id, now))
            .ok_or(ScriptAnimationError::UnknownObject)?;
        self.Changed(id);
        Ok(())
    }

    /// Animation::play on the object.
    fn Play(&mut self, id: u64) -> Result<(), ScriptAnimationError> {
        let now = self.ObjectTime(id);
        self.WithPlayback(id, |mut playback, _| playback.Play(now))
            .ok_or(ScriptAnimationError::UnknownObject)?;
        self.Changed(id);
        Ok(())
    }

    /// Animation::finish on the object.
    fn Finish(&mut self, id: u64) -> Result<(), ScriptAnimationError> {
        let now = self.ObjectTime(id);
        self.WithPlayback(id, |mut playback, script| playback.Finish(script, id, now))
            .ok_or(ScriptAnimationError::UnknownObject)??;
        self.Changed(id);
        Ok(())
    }

    /// Animation::cancel on the object (animation.cc:3388-3434): a
    /// CSSAnimation becomes idle and leaves the cascade but stays in the
    /// element's CSS animations until its animation-name changes; a
    /// CSSTransition leaves CSSAnimations::transitions_.
    fn Cancel(&mut self, id: u64) -> Result<(), ScriptAnimationError> {
        let now = self.Now();
        let timeline_time = self.time.CSSTimelineTime();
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
            effect
                .object
                .Cancel(script, id, playback.Pending(), timeline_time);
            // The cancel reaches the AnimationEventDelegate with the null
            // phase: animationcancel unless it had finished.
            let local_time = playback.LocalTime(now);
            OnAnimationEventCondition(
                effect,
                Phase::None,
                None,
                local_time,
                &mut self.output.events,
            );
            effect.object.cancelled = true;
            effect.start_time = None;
            effect.hold_time = 0.0;
        } else if !engine.transitions.CancelFromScript(
            id,
            now,
            script,
            timeline_time,
            &mut self.output,
        ) {
            return Ok(());
        }
        self.Changed(id);
        Ok(())
    }
}

impl CSSAnimationEngine {
    pub(crate) fn RunObjects(
        &mut self,
        context: &mut CSSAnimationContext<'_>,
        operation: &mut dyn FnMut(&mut CSSAnimationObjects<'_>),
    ) -> (bool, AnimationOutput) {
        let mut objects = RetainedObjects {
            engine: self,
            time: context.timeline.Time(),
            script: context.script,
            changed: false,
            output: AnimationOutput::default(),
        };
        operation(&mut objects);
        (objects.changed, objects.output)
    }
}
