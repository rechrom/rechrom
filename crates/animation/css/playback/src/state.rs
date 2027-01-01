//! Blink core/animation/animation.cc:696-698,1557-1586,1629-1717,2029-2133.
use animation_data::CSSPlayState;
use web_animations::{
    script_animation::{
        AnimationEventKind, AnimationPromiseKind, AnimationPromiseState, PromiseSlot,
        ScriptAnimationError, ScriptAnimationNotification, ScriptPlayState,
    },
    ScriptAnimationSlot,
};

/// Animation's TimeTolerance (animation.cc, one microsecond) in seconds.
const TIME_TOLERANCE_SECONDS: f64 = 0.000_001;

// ------------------------------------------------------------ state

/// The Animation state of one CSSAnimation / CSSTransition that is not its
/// timing: what Blink's Animation base class holds for script.
#[derive(Clone, Copy, Debug, Default)]
pub struct CSSAnimationObjectState {
    /// Animation::ready_promise_ / finished_promise_.
    ready: PromiseSlot,
    finished: PromiseSlot,
    /// Animation::hold_time_ at the end of continuous playback. Pending
    /// play and pause have their own hold value in CSSPlaybackMut.
    pub finish_hold_time: Option<f64>,
    previous_current_time: Option<f64>,
    /// Animation::committed_finish_notification_.
    committed_finish_notification: bool,
    /// CSSAnimation::ignore_css_play_state_ (css_animation.cc:45-57) with
    /// the play state script's play() / pause() left: once set, the
    /// animation-play-state of later style updates is ignored.
    pub play_state_override: Option<CSSPlayState>,
    /// Animation::cancel from script: the CSSAnimation stays in
    /// CSSAnimations::running_animations_ but is idle.
    pub cancelled: bool,
}

impl CSSAnimationObjectState {
    /// Animation::Paused for a CSS animation whose animation-play-state is
    /// `css_play_state`.
    pub fn IsPaused(&self, css_play_state: CSSPlayState) -> bool {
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
    fn ResolvePromise(
        &mut self,
        script: &mut ScriptAnimationSlot,
        id: u64,
        kind: AnimationPromiseKind,
    ) {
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
    pub fn ResolveReady(&mut self, script: &mut ScriptAnimationSlot, id: u64) {
        self.ResolvePromise(script, id, AnimationPromiseKind::Ready);
    }

    /// Animation::cancel (animation.cc:3388-3434) of an animation that is
    /// not idle, whether script or a style update (CSSAnimations::
    /// MaybeApplyPendingUpdate) cancels it: ResetPendingTasks rejects the
    /// ready promise of a pending play, the finished promise rejects (or
    /// resets once resolved) and the cancel AnimationPlaybackEvent queues.
    pub fn Cancel(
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
        self.ResetFinishHold();
        script.Notify(ScriptAnimationNotification::QueueEvent {
            animation: id,
            kind: AnimationEventKind::Cancel,
            current_time: None,
            timeline_time,
        });
    }

    /// Drop the old continuous playback time on cancel, replay or a
    /// timeline change. The new timeline computes its own aligned start.
    pub fn ResetFinishHold(&mut self) {
        self.finish_hold_time = None;
        self.previous_current_time = None;
    }

    /// Animation::UpdateFinishedState (animation.cc:2029-2105), continuous
    /// forward playback. CalculateCurrentTime ignores an existing hold,
    /// while CurrentTimeInternal used by the effect and script observes it.
    pub fn UpdateFinishHold(&mut self, playback: CSSAnimationPlayback, now: f64) {
        let Some(start) = playback
            .start_time
            .filter(|_| !playback.paused && !playback.cancelled)
        else {
            return;
        };
        let current = now - start;
        self.finish_hold_time =
            (current >= playback.effect_end - TIME_TOLERANCE_SECONDS).then(|| {
                self.previous_current_time
                    .unwrap_or(playback.effect_end)
                    .max(playback.effect_end)
            });
        self.previous_current_time = Some(self.finish_hold_time.unwrap_or(current));
    }

    /// Animation::UpdateFinishedState's notification half
    /// (animation.cc:2029-2133) with CommitFinishNotification
    /// (animation.cc:2168-2190) run synchronously: a finished animation
    /// resolves its finished promise and queues the finish
    /// AnimationPlaybackEvent once; one that is no longer finished gets a
    /// new finished promise.
    pub fn UpdateFinishedState(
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
pub struct CSSAnimationPlayback {
    pub start_time: Option<f64>,
    pub hold_time: f64,
    pub finish_hold_time: Option<f64>,
    pub paused: bool,
    pub cancelled: bool,
    /// AnimationEffect's end time: delay plus active duration, at least 0.
    pub effect_end: f64,
}

impl CSSAnimationPlayback {
    /// Animation::CurrentTimeInternal (animation.cc:696-698): the hold time
    /// while pending, paused or finished, else the timeline time since
    /// the start time.
    pub fn LocalTime(&self, now: f64) -> f64 {
        match self.start_time {
            Some(start) if !self.paused => self.finish_hold_time.unwrap_or(now - start),
            _ => self.hold_time,
        }
    }

    /// Animation::pending: a pending play task.
    pub fn Pending(&self) -> bool {
        !self.cancelled && !self.paused && self.start_time.is_none()
    }

    /// Animation::Limited (animation.cc:467-476) of a running animation at
    /// rate 1: its current time reached the effect end.
    pub fn Finished(&self, now: f64) -> bool {
        !self.cancelled
            && !self.paused
            && self.LocalTime(now) >= self.effect_end - TIME_TOLERANCE_SECONDS
    }

    /// Animation::CalculateAnimationPlayState (animation.cc:1557-1586).
    pub fn PlayState(&self, now: f64) -> ScriptPlayState {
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
    pub fn CurrentTimeMs(&self, now: f64) -> Option<f64> {
        (!self.cancelled).then(|| self.LocalTime(now) * 1000.0)
    }
}

/// The mutable Animation timing of one CSS animation or transition, for
/// one script operation.
pub struct CSSPlaybackMut<'a> {
    pub start_time: &'a mut Option<f64>,
    pub hold_time: &'a mut f64,
    pub object: &'a mut CSSAnimationObjectState,
    /// The animation-play-state of the CSS animation (running for a
    /// transition).
    pub css_play_state: CSSPlayState,
    pub effect_end: f64,
}

impl CSSPlaybackMut<'_> {
    fn View(&self) -> CSSAnimationPlayback {
        CSSAnimationPlayback {
            start_time: *self.start_time,
            hold_time: *self.hold_time,
            finish_hold_time: self.object.finish_hold_time,
            paused: self.object.IsPaused(self.css_play_state),
            cancelled: self.object.cancelled,
            effect_end: self.effect_end,
        }
    }

    /// Animation::ready / finished read.
    pub fn ReadPromise(
        &mut self,
        kind: AnimationPromiseKind,
        now: f64,
    ) -> (u64, AnimationPromiseState) {
        let view = self.View();
        self.object
            .ReadPromise(kind, view.Pending(), view.Finished(now))
    }

    /// CSSAnimation::pause (css_animation.cc:45-50) -> Animation::pause
    /// (animation.cc:1629-1717): the hold time is the current time (0 for
    /// an idle animation) and ignore_css_play_state_ is set. Gap: the pause
    /// task commits at once (Blink waits for the next frame), so the ready
    /// promise resolves now.
    pub fn Pause(&mut self, script: &mut ScriptAnimationSlot, id: u64, now: f64) {
        let view = self.View();
        self.object.play_state_override = Some(CSSPlayState::Paused);
        if view.paused && !view.cancelled {
            return;
        }
        *self.hold_time = if view.cancelled {
            0.0
        } else {
            view.LocalTime(now)
        };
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
    pub fn Play(&mut self, now: f64) {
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
        self.object.ResetFinishHold();
        if !view.Pending() {
            self.object.ResetPromise(AnimationPromiseKind::Ready);
        }
    }

    /// Animation::finish (animation.cc:1983-2027): the current time becomes
    /// the effect end; a pending play commits. Gap: an animation paused by
    /// animation-play-state stays paused at its end.
    pub fn Finish(
        &mut self,
        script: &mut ScriptAnimationSlot,
        id: u64,
        now: f64,
    ) -> Result<(), ScriptAnimationError> {
        if self.effect_end.is_infinite() {
            return Err(ScriptAnimationError::InvalidState(
                "Cannot finish Animation with an infinite target effect end.",
            ));
        }
        let view = self.View();
        self.object.cancelled = false;
        *self.hold_time = self.effect_end;
        self.object.finish_hold_time = Some(self.effect_end);
        self.object.previous_current_time = Some(self.effect_end);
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
