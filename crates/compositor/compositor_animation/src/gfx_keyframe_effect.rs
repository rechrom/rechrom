// Translation status: complete
// Source: ui/gfx/animation/keyframe/keyframe_effect.h:1-133
// Source: ui/gfx/animation/keyframe/keyframe_effect.cc:1-374
use crate::{
    gfx_keyframe_model::{AnimationCurve, Direction, LimitDirection, RunState},
};
use scroll_animation::{TimeDelta, TimeTicks};
use std::{collections::BTreeSet, ops::Range};
// Source dependency: ui/gfx/animation/keyframe/transition.h:17-30; .cc:9-18.
#[derive(Clone)]
pub struct Transition {
    pub duration: TimeDelta,
    pub target_properties: BTreeSet<i32>,
}
impl Default for Transition {
    fn default() -> Self {
        Self {
            duration: TimeDelta::Milliseconds(225),
            target_properties: BTreeSet::new(),
        }
    }
}
// Kept: gfx::KeyframeModel virtual base (cc::KeyframeModel overrides it), impl in compositor_animation
pub trait EffectModel: Sized {
    type Curve: AnimationCurve;
    fn id(&self) -> i32;
    fn TargetProperty(&self) -> i32;
    fn run_state(&self) -> RunState;
    fn SetRunState(&mut self, state: RunState);
    fn iterations(&self) -> f64;
    fn direction(&self) -> Direction;
    fn playback_rate(&self) -> f64;
    fn hold_time(&self) -> Option<TimeDelta>;
    fn set_hold_time(&mut self, t: Option<TimeDelta>);
    fn set_start_time(&mut self, t: TimeTicks);
    fn curve(&self) -> Option<&Self::Curve>;
    fn Reverse(&mut self, now: TimeTicks);
    fn is_finished(&self) -> bool;
    fn IsFinishedAt(&self, now: TimeTicks) -> bool;
    fn HasActiveTime(&self, now: TimeTicks) -> bool;
    fn TrimTimeToCurrentIteration(
        &self,
        now: TimeTicks,
        limit: Option<&mut LimitDirection>,
    ) -> TimeDelta;
}
/// Source virtual dispatch and clock/curve targets are lent per call. An
/// overriding cc runtime forwards RemoveRange to its canonical same-stem body.
// Kept: gfx::KeyframeEffect virtuals cc::KeyframeEffect overrides (Tick, RemoveKeyframeModelRange), impl in compositor_animation
pub trait EffectRuntime<M: EffectModel> {
    fn Now(&self) -> TimeTicks;
    fn TickCurve(
        &mut self,
        curve: &M::Curve,
        time: TimeDelta,
        property: i32,
        model: &M,
        limit: LimitDirection,
    );
    fn RemoveRange(&mut self, models: &mut Vec<Box<M>>, range: Range<usize>);
    fn AddModel(&mut self, models: &mut Vec<Box<M>>, model: Box<M>);
}
// Source: ui/gfx/animation/keyframe/keyframe_effect.cc:17-18. Native sequence-local counters.
thread_local! {static s_next_keyframe_model_id:std::cell::Cell<i32>=const{std::cell::Cell::new(1)};static s_next_group_id:std::cell::Cell<i32>=const{std::cell::Cell::new(1)};}
// Source: ui/gfx/animation/keyframe/keyframe_effect.h:126-129
pub struct KeyframeEffect<M> {
    keyframe_models_: Vec<Box<M>>,
    transition_: Transition,
}
impl<M> Default for KeyframeEffect<M> {
    fn default() -> Self {
        Self {
            keyframe_models_: Vec::new(),
            transition_: Transition::default(),
        }
    }
}
impl<M: EffectModel> KeyframeEffect<M> {
    // Source: ui/gfx/animation/keyframe/keyframe_effect.cc:113-125
    pub fn GetNextKeyframeModelId() -> i32 {
        s_next_keyframe_model_id.with(|id| {
            let value = id.get();
            id.set(value.wrapping_add(1));
            value
        })
    }
    pub fn GetNextGroupId() -> i32 {
        s_next_group_id.with(|id| {
            let value = id.get();
            id.set(value.wrapping_add(1));
            value
        })
    }
    pub fn new() -> Self {
        Self::default()
    }
    pub fn AddKeyframeModel(&mut self, model: Box<M>) {
        self.keyframe_models_.push(model);
    }
    // Source: ui/gfx/animation/keyframe/keyframe_effect.cc:127-156
    // std::stable_partition uses a temporary buffer of owning handles. Only Box
    // handles move here; resident model allocations and their identity stay fixed.
    fn Partition(&mut self, predicate: impl Fn(&M) -> bool) -> usize {
        let mut kept = Vec::with_capacity(self.keyframe_models_.len());
        let mut removed = Vec::new();
        for model in self.keyframe_models_.drain(..) {
            if predicate(&model) {
                kept.push(model);
            } else {
                removed.push(model);
            }
        }
        let first = kept.len();
        kept.append(&mut removed);
        self.keyframe_models_ = kept;
        first
    }
    pub fn RemoveKeyframeModel(&mut self, id: i32, context: &mut impl EffectRuntime<M>) {
        let first = self.Partition(|model| model.id() != id);
        let end = self.keyframe_models_.len();
        context.RemoveRange(&mut self.keyframe_models_, first..end);
    }
    pub fn RemoveKeyframeModels(&mut self, property: i32, context: &mut impl EffectRuntime<M>) {
        let first = self.Partition(|model| model.TargetProperty() != property);
        let end = self.keyframe_models_.len();
        context.RemoveRange(&mut self.keyframe_models_, first..end);
    }
    pub fn RemoveAllKeyframeModels(&mut self, context: &mut impl EffectRuntime<M>) {
        let end = self.keyframe_models_.len();
        context.RemoveRange(&mut self.keyframe_models_, 0..end);
    }
    // Source: ui/gfx/animation/keyframe/keyframe_effect.cc:158-166
    pub fn Tick(&mut self, now: TimeTicks, context: &mut impl EffectRuntime<M>) -> bool {
        self.TickInternal(now, true, context)
    }
    pub fn RemoveKeyframeModelRange(models: &mut Vec<Box<M>>, range: Range<usize>) {
        models.drain(range).for_each(drop);
    }
    // Source: ui/gfx/animation/keyframe/keyframe_effect.cc:168-186
    pub fn TickKeyframeModel(now: TimeTicks, model: &M, context: &mut impl EffectRuntime<M>) {
        if (!matches!(
            model.run_state(),
            RunState::STARTING
                | RunState::RUNNING
                | RunState::PAUSED
                | RunState::PAUSED_EXCLUSIVE
                | RunState::WAITING_FOR_DELETION
        )) || !model.HasActiveTime(now)
        {
            return;
        }
        let curve = model.curve().unwrap();
        let mut limit = LimitDirection::RIGHT;
        let trimmed = model.TrimTimeToCurrentIteration(now, Some(&mut limit));
        context.TickCurve(curve, trimmed, model.TargetProperty(), model, limit);
    }
    // Source: ui/gfx/animation/keyframe/keyframe_effect.cc:188-210
    fn TickInternal(
        &mut self,
        now: TimeTicks,
        include_infinite: bool,
        context: &mut impl EffectRuntime<M>,
    ) -> bool {
        self.StartKeyframeModels(now, include_infinite);
        let mut active = false;
        for model in &self.keyframe_models_ {
            if !include_infinite && model.iterations() == f64::INFINITY {
                continue;
            }
            Self::TickKeyframeModel(now, model, context);
            active = true;
        }
        self.keyframe_models_
            .retain(|model| !(!model.is_finished() && model.IsFinishedAt(now)));
        self.StartKeyframeModels(now, include_infinite);
        active
    }
    // Source: ui/gfx/animation/keyframe/keyframe_effect.cc:212-224
    pub fn FinishAll(&mut self, context: &mut impl EffectRuntime<M>) {
        let now = context.Now();
        self.TickInternal(now, false, context);
        self.TickInternal(TimeTicks::Max(), false, context);
        #[cfg(debug_assertions)]
        for model in &self.keyframe_models_ {
            debug_assert_eq!(model.iterations(), f64::INFINITY);
        }
    }
    // Source: ui/gfx/animation/keyframe/keyframe_effect.cc:226-233
    pub fn SetTransitionedProperties(&mut self, properties: &BTreeSet<i32>) {
        self.transition_.target_properties = properties.clone();
    }
    pub fn SetTransitionDuration(&mut self, d: TimeDelta) {
        self.transition_.duration = d;
    }
    // Source: ui/gfx/animation/keyframe/keyframe_effect.cc:272-303
    pub fn IsAnimatingProperty(&self, property: i32) -> bool {
        for model in &self.keyframe_models_ {
            if model.TargetProperty() == property {
                return true;
            }
        }
        false
    }
    pub fn IsAnimating(&self) -> bool {
        !self.keyframe_models_.is_empty()
    }
    // Source: ui/gfx/animation/keyframe/keyframe_effect.cc:305-337
    fn StartKeyframeModels(&mut self, now: TimeTicks, include_infinite: bool) {
        let mut properties = [false; 32];
        for model in &self.keyframe_models_ {
            if !include_infinite && model.iterations() == f64::INFINITY {
                continue;
            }
            if matches!(
                model.run_state(),
                RunState::RUNNING | RunState::PAUSED | RunState::PAUSED_EXCLUSIVE
            ) {
                properties[model.TargetProperty() as usize] = true;
            }
        }
        for model in &mut self.keyframe_models_ {
            if !include_infinite && model.iterations() == f64::INFINITY {
                continue;
            }
            let property = model.TargetProperty() as usize;
            if !properties[property]
                && model.run_state() == RunState::WAITING_FOR_TARGET_AVAILABILITY
            {
                properties[property] = true;
                model.SetRunState(RunState::RUNNING);
                model.set_start_time(
                    now - model.hold_time().unwrap_or_default() / model.playback_rate(),
                );
                model.set_hold_time(None);
            }
        }
    }
    // Source: ui/gfx/animation/keyframe/keyframe_effect.cc:339-364
    pub fn GetRunningKeyframeModelForProperty(&self, property: i32) -> Option<&M> {
        for model in &self.keyframe_models_ {
            if matches!(
                model.run_state(),
                RunState::RUNNING | RunState::PAUSED | RunState::PAUSED_EXCLUSIVE
            ) && model.TargetProperty() == property
            {
                return Some(model);
            }
        }
        None
    }
    pub fn GetRunningKeyframeModelForPropertyMutable(&mut self, property: i32) -> Option<&mut M> {
        for model in &mut self.keyframe_models_ {
            if matches!(
                model.run_state(),
                RunState::RUNNING | RunState::PAUSED | RunState::PAUSED_EXCLUSIVE
            ) && model.TargetProperty() == property
            {
                return Some(model);
            }
        }
        None
    }
    pub fn GetKeyframeModel(&self, property: i32) -> Option<&M> {
        for i in 0..self.keyframe_models_.len() {
            let index = self.keyframe_models_.len() - i - 1;
            if self.keyframe_models_[index].TargetProperty() == property {
                return Some(&self.keyframe_models_[index]);
            }
        }
        None
    }
    pub fn GetKeyframeModelById(&self, id: i32) -> Option<&M> {
        for model in &self.keyframe_models_ {
            if model.id() == id {
                return Some(model);
            }
        }
        None
    }
    pub fn GetKeyframeModelByIdMutable(&mut self, id: i32) -> Option<&mut M> {
        for model in &mut self.keyframe_models_ {
            if model.id() == id {
                return Some(model);
            }
        }
        None
    }
    // Source: ui/gfx/animation/keyframe/keyframe_effect.h:57-67
    pub fn keyframe_models(&self) -> &Vec<Box<M>> {
        &self.keyframe_models_
    }
    pub fn keyframe_models_mut(&mut self) -> &mut Vec<Box<M>> {
        &mut self.keyframe_models_
    }
    pub fn transition(&self) -> &Transition {
        &self.transition_
    }
    pub fn set_transition(&mut self, t: &Transition) {
        self.transition_ = t.clone();
    }
}

// Source native virtual model interfaces resolve to the resident base owner.
impl<C: AnimationCurve> EffectModel for crate::gfx_keyframe_model::KeyframeModel<C> {
    type Curve = C;
    fn id(&self) -> i32 {
        self.id()
    }
    fn TargetProperty(&self) -> i32 {
        self.TargetProperty()
    }
    fn run_state(&self) -> RunState {
        self.run_state()
    }
    fn SetRunState(&mut self, state: RunState) {
        self.SetRunState(state);
    }
    fn iterations(&self) -> f64 {
        self.iterations()
    }
    fn direction(&self) -> Direction {
        self.direction()
    }
    fn playback_rate(&self) -> f64 {
        self.playback_rate()
    }
    fn hold_time(&self) -> Option<TimeDelta> {
        self.hold_time()
    }
    fn set_hold_time(&mut self, t: Option<TimeDelta>) {
        self.set_hold_time(t);
    }
    fn set_start_time(&mut self, t: TimeTicks) {
        self.set_start_time(t);
    }
    fn curve(&self) -> Option<&C> {
        self.curve()
    }
    fn Reverse(&mut self, now: TimeTicks) {
        self.Reverse(now, false);
    }
    fn is_finished(&self) -> bool {
        self.is_finished()
    }
    fn IsFinishedAt(&self, now: TimeTicks) -> bool {
        self.IsFinishedAt(now, false)
    }
    fn HasActiveTime(&self, now: TimeTicks) -> bool {
        self.HasActiveTime(now, false)
    }
    fn TrimTimeToCurrentIteration(
        &self,
        now: TimeTicks,
        limit: Option<&mut LimitDirection>,
    ) -> TimeDelta {
        self.TrimTimeToCurrentIteration(now, false, limit)
    }
}
impl<C: crate::keyframe_model::KeyframeCurve> EffectModel
    for crate::keyframe_model::KeyframeModel<C>
{
    type Curve = C;
    fn id(&self) -> i32 {
        self.base().id()
    }
    fn TargetProperty(&self) -> i32 {
        self.TargetProperty()
    }
    fn run_state(&self) -> RunState {
        self.base().run_state()
    }
    fn SetRunState(&mut self, state: RunState) {
        self.SetRunState(state);
    }
    fn iterations(&self) -> f64 {
        self.base().iterations()
    }
    fn direction(&self) -> Direction {
        self.base().direction()
    }
    fn playback_rate(&self) -> f64 {
        self.base().playback_rate()
    }
    fn hold_time(&self) -> Option<TimeDelta> {
        self.base().hold_time()
    }
    fn set_hold_time(&mut self, t: Option<TimeDelta>) {
        self.base_mut().set_hold_time(t);
    }
    fn set_start_time(&mut self, t: TimeTicks) {
        self.base_mut().set_start_time(t);
    }
    fn curve(&self) -> Option<&C> {
        self.base().curve()
    }
    fn Reverse(&mut self, now: TimeTicks) {
        self.Reverse(now);
    }
    fn is_finished(&self) -> bool {
        self.base().is_finished()
    }
    fn IsFinishedAt(&self, now: TimeTicks) -> bool {
        self.IsFinishedAt(now)
    }
    fn HasActiveTime(&self, now: TimeTicks) -> bool {
        self.HasActiveTime(now)
    }
    fn TrimTimeToCurrentIteration(
        &self,
        now: TimeTicks,
        limit: Option<&mut LimitDirection>,
    ) -> TimeDelta {
        self.TrimTimeToCurrentIteration(now, limit)
    }
}
