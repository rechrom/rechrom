//! requestAnimationFrame: Blink ScriptedAnimationController and its
//! FrameRequestCallbackCollection (core/dom/scripted_animation_controller.cc,
//! core/dom/frame_request_callback_collection.cc at 6c1d401f). Moved from
//! crates/script/webapi/webapi/src/window_bindings.rs. The facade's Window bindings
//! dispatch requestAnimationFrame/cancelAnimationFrame here and run the
//! collected callbacks through `RunAnimationFrameCallbacks`, releasing the
//! Window borrow around each script call.

use foundation::begin_frame::BeginFrameSource;
use javascript::javascript_runtime::JavaScriptFunction;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// One registered frame callback; a cancelled entry that is being invoked
/// keeps its slot without a callback.
pub type FrameCallbackEntry = (u64, Option<JavaScriptFunction>);

/// ScriptedAnimationController's vfc_execution_queue_ presence
/// (scripted_animation_controller.cc ScheduleVideoFrameCallbacksExecution),
/// shared with the Window's media elements: their
/// VideoFrameCallbackRequesterImpl::ScheduleWindowRaf runs from a media task
/// without the Window, queues its execution on the elements' own queue and
/// marks it here, which requests the frame (ScheduleAnimationIfNeeded with
/// BeginMainFrameReason::kVideoFrameCallback).
#[derive(Default)]
pub struct VideoFrameCallbackScheduling {
    pending: Cell<bool>,
    begin_frame_source: RefCell<Option<Arc<dyn BeginFrameSource>>>,
    fallback_due: Cell<Option<Instant>>,
}

impl VideoFrameCallbackScheduling {
    /// ScriptedAnimationController::ScheduleVideoFrameCallbacksExecution.
    pub fn ScheduleVideoFrameCallbacksExecution(&self) {
        self.pending.set(true);
        if let Some(source) = &*self.begin_frame_source.borrow() {
            source.request_begin_frame();
        } else if self.fallback_due.get().is_none() {
            self.fallback_due.set(Some(Instant::now() + Duration::from_millis(16)));
        }
    }
}

#[derive(Default)]
pub struct ScriptedAnimationController {
    // FrameRequestCallbackCollection (core/dom/
    // frame_request_callback_collection.h at 6c1d401f): frame_callbacks_ in
    // registration (= id) order, and callbacks_to_invoke_, the list swapped
    // out for the frame being run. A cancelled entry that is being invoked
    // keeps its slot without a callback. The two buffers trade places every
    // frame, so a registration does not reallocate.
    animation_callbacks: Vec<FrameCallbackEntry>,
    animation_callbacks_to_invoke: Vec<FrameCallbackEntry>,
    animation_fallback_due: Option<Instant>,
    animation_dispatching: bool,
    last_animation_frame: Option<Instant>,
    begin_frame_source: Option<Arc<dyn BeginFrameSource>>,
    video_frame_callbacks: Option<Rc<VideoFrameCallbackScheduling>>,
}

impl ScriptedAnimationController {
    pub fn new() -> Self {
        Self::default()
    }

    /// LocalDOMWindow::requestAnimationFrame ->
    /// ScriptedAnimationController::RegisterFrameCallback ->
    /// FrameRequestCallbackCollection::RegisterFrameCallback: append to
    /// frame_callbacks_ (a reused buffer).
    pub fn RegisterFrameCallback(&mut self, id: u64, callback: JavaScriptFunction) {
        self.animation_callbacks.push((id, Some(callback)));
        browser_tracing::timeline::animation("RequestAnimationFrame", id);
        // PageAnimator::ScheduleVisualUpdate returns while
        // servicing_animations_; ScriptedAnimationController::
        // ServiceScriptedAnimations requests the next frame once,
        // after its callbacks (ScheduleAnimationIfNeeded). A rAF
        // registered by a frame callback posts no frame request
        // from inside that callback.
        if !self.animation_dispatching {
            self.ScheduleAnimationFrame();
        }
    }

    /// FrameRequestCallbackCollection::CancelFrameCallback: erase a pending
    /// entry; an entry of the running frame is only marked cancelled. Both
    /// lists are id-ordered.
    pub fn CancelFrameCallback(&mut self, id: u64) {
        if let Ok(index) = self
            .animation_callbacks
            .binary_search_by_key(&id, |(id, _)| *id)
        {
            browser_tracing::timeline::animation("CancelAnimationFrame", id);
            self.animation_callbacks.remove(index);
        } else if let Ok(index) = self
            .animation_callbacks_to_invoke
            .binary_search_by_key(&id, |(id, _)| *id)
        {
            browser_tracing::timeline::animation("CancelAnimationFrame", id);
            self.animation_callbacks_to_invoke[index].1 = None;
        }
        if !self.HasPendingAnimationFrames() {
            self.animation_fallback_due = None;
        }
    }

    /// The scheduling the Window's media elements share (bound when they
    /// are created).
    pub fn VideoFrameCallbackScheduling(&mut self) -> Rc<VideoFrameCallbackScheduling> {
        self.video_frame_callbacks.get_or_insert_with(|| Rc::new(VideoFrameCallbackScheduling {
            begin_frame_source: RefCell::new(self.begin_frame_source.clone()),
            ..Default::default()
        })).clone()
    }

    /// ScriptedAnimationController::ExecuteVideoFrameCallbacks' gate, run
    /// before the frame's requestAnimationFrame callbacks
    /// (page_animator.cc:326-337): whether executions are queued for a
    /// frame newer than the last one; the queue's mark is taken.
    pub fn TakeVideoFrameCallbacksExecution(&mut self, frame_time: Instant) -> bool {
        let Some(video) = &self.video_frame_callbacks else { return false };
        if self.animation_dispatching
            || !video.pending.get()
            || self.last_animation_frame.is_some_and(|last| frame_time <= last)
        {
            return false;
        }
        video.pending.set(false);
        video.fallback_due.set(None);
        true
    }

    /// HasFrameCallback: requestAnimationFrame callbacks or queued video
    /// frame callback executions.
    pub fn HasPendingAnimationFrames(&self) -> bool {
        self.video_frame_callbacks.as_ref().is_some_and(|video| video.pending.get())
            || !self.animation_callbacks.is_empty()
            || self
                .animation_callbacks_to_invoke
                .iter()
                .any(|(_, callback)| callback.is_some())
    }

    pub fn ScheduleAnimationFrame(&mut self) {
        if !self.HasPendingAnimationFrames() {
            return;
        }
        if let Some(source) = &self.begin_frame_source {
            source.request_begin_frame();
        } else if self.animation_fallback_due.is_none() {
            self.animation_fallback_due = Some(Instant::now() + Duration::from_millis(16));
        }
    }

    pub fn SetBeginFrameSource(&mut self, source: Option<Arc<dyn BeginFrameSource>>) {
        if let Some(video) = &self.video_frame_callbacks {
            *video.begin_frame_source.borrow_mut() = source.clone();
            video.fallback_due.set(None);
        }
        self.begin_frame_source = source;
        self.animation_fallback_due = None;
        self.ScheduleAnimationFrame();
    }

    /// Headless users without an embedder source retain a natural timed
    /// frame fallback; this is its deadline.
    pub fn FallbackDue(&self) -> Option<Instant> {
        let video_due = self.video_frame_callbacks.as_ref().and_then(|video| video.fallback_due.get());
        match (self.animation_fallback_due, video_due) {
            (Some(raf), Some(vfc)) => Some(raf.min(vfc)),
            (raf, vfc) => raf.or(vfc),
        }
    }

    /// Take the timed fallback frame if it is due at `now` and not later
    /// than the next timer. Attached sources exclusively drive animation
    /// frames.
    pub fn TakeFallbackFrame(&mut self, now: Instant, next_timer_due: Option<Instant>) -> bool {
        let Some(due) = self.FallbackDue() else {
            return false;
        };
        if self.begin_frame_source.is_none()
            && !self.animation_dispatching
            && due <= now
            && next_timer_due.is_none_or(|timer_due| due <= timer_due)
        {
            self.animation_fallback_due = None;
            if let Some(video) = &self.video_frame_callbacks {
                video.fallback_due.set(None);
            }
            return true;
        }
        false
    }

    /// FrameRequestCallbackCollection::ExecuteFrameCallbacks, first half:
    /// returns false when a frame is already running or `frame_time` is not
    /// newer than the last frame. Otherwise swaps callbacks_to_invoke_ with
    /// frame_callbacks_: the emptied to-invoke buffer of the previous frame
    /// receives the new registrations; no key list is collected.
    pub fn BeginFrame(&mut self, frame_time: Instant) -> bool {
        if self.animation_dispatching
            || self
                .last_animation_frame
                .is_some_and(|last| frame_time <= last)
        {
            return false;
        }
        self.animation_dispatching = true;
        self.last_animation_frame = Some(frame_time);
        self.animation_fallback_due = None;
        debug_assert!(self.animation_callbacks_to_invoke.is_empty());
        std::mem::swap(
            &mut self.animation_callbacks,
            &mut self.animation_callbacks_to_invoke,
        );
        true
    }

    /// The callback at `index` of the running frame: `None` past the end
    /// (or after a reset emptied the list), `Some(None)` for a cancelled
    /// entry. The callback is taken out of its slot.
    pub fn TakeCallbackToInvoke(&mut self, index: usize) -> Option<Option<(u64, JavaScriptFunction)>> {
        self.animation_callbacks_to_invoke
            .get_mut(index)
            .map(|(id, callback)| callback.take().map(|callback| (*id, callback)))
    }

    /// ExecuteFrameCallbacks, second half, then
    /// ScheduleAnimationIfNeeded.
    pub fn FinishFrame(&mut self) {
        // A destroyed realm stops the frame early; its unrun callbacks
        // stay registered ahead of the newer ones, in id order.
        if self
            .animation_callbacks_to_invoke
            .iter()
            .any(|(_, callback)| callback.is_some())
        {
            self.animation_callbacks_to_invoke
                .retain(|(_, callback)| callback.is_some());
            self.animation_callbacks_to_invoke
                .append(&mut self.animation_callbacks);
            std::mem::swap(
                &mut self.animation_callbacks,
                &mut self.animation_callbacks_to_invoke,
            );
        }
        // Keep the buffer's capacity for the next frame's swap.
        self.animation_callbacks_to_invoke.clear();
        self.animation_dispatching = false;
        self.ScheduleAnimationFrame();
    }

    /// LocalDOMWindow::FrameDestroyed stops the animation task source and
    /// detaches the BeginFrame source.
    pub fn Reset(&mut self) {
        self.animation_callbacks.clear();
        self.animation_callbacks_to_invoke.clear();
        self.animation_fallback_due = None;
        self.begin_frame_source = None;
        if let Some(video) = self.video_frame_callbacks.take() {
            video.pending.set(false);
            video.fallback_due.set(None);
            *video.begin_frame_source.borrow_mut() = None;
        }
    }
}
