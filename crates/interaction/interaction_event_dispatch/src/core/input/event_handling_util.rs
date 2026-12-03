// Copyright 2016 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/input/event_handling_util.h:1-103
// Source: third_party/blink/renderer/core/input/event_handling_util.cc:1-251
// Rust modules replace includes/namespaces. The frame hit-test helpers
// (HitTestResultInFrame, ContentPointFromRootFrame, PerformMouseEventHitTest,
// SubframeForTargetNode, GetTargetSubframe) run on the concrete frame owners in
// the interaction facade's EventHandler frame binding.

use std::rc::Rc;
use std::time::Duration;

use interaction_input::base::time::time::TimeTicks;
use interaction_input::public::common::input::web_input_event::WebInputEvent;

use crate::core::dom::events::event_dispatch_result::DispatchEventResult;
pub use crate::public::platform::web_input_event_result::WebInputEventResult;

// Source: event_handling_util.cc:138-148
// FrameView retains its own stability history. Dispatch supplies the original
// input timestamp to these two narrow read-only queries.
// Kept: embedder service; the Page's LocalFrameView (browser) owns the
// rect-in-parent stability history.
pub trait FrameStability {
    fn RectInParentIsStableForIOv2(&self, timestamp: TimeTicks) -> bool;
    fn RectInParentIsStable(&self, timestamp: TimeTicks) -> bool;
}

pub struct FrameDiscardInput<'a> {
    pub is_cross_origin_to_outermost_main_frame: bool,
    pub needs_occlusion_tracking: bool,
    pub view: &'a dyn FrameStability,
}

// Source: event_handling_util.h:79-83
pub const kDiscardedEventMistakeInterval: Duration = Duration::from_secs(5);

// Source: event_handling_util.h:85-94; .cc:244-248
// Rc owners replace Member tracing while retaining the same live identities.
pub struct PointerEventTarget<E: ?Sized, F: ?Sized, S: ?Sized> {
    pub target_element: Option<Rc<E>>,
    pub target_frame: Option<Rc<F>>,
    pub scrollbar: Option<Rc<S>>,
}
impl<E: ?Sized, F: ?Sized, S: ?Sized> Default for PointerEventTarget<E, F, S> {
    fn default() -> Self {
        Self {
            target_element: None,
            target_frame: None,
            scrollbar: None,
        }
    }
}


// Source: event_handling_util.h:32-33; .cc:48-67
pub fn MergeEventResult(
    result_a: WebInputEventResult,
    result_b: WebInputEventResult,
) -> WebInputEventResult {
    const _: () = assert!(WebInputEventResult::kNotHandled as i32 == 0);
    const _: () = assert!(
        (WebInputEventResult::kHandledSuppressed as i32)
            < WebInputEventResult::kHandledApplication as i32
    );
    const _: () = assert!(
        (WebInputEventResult::kHandledApplication as i32)
            < WebInputEventResult::kHandledSystem as i32
    );
    std::cmp::max(result_a, result_b)
}

// Source: event_handling_util.h:34; .cc:69-82
pub fn ToWebInputEventResult(result: DispatchEventResult) -> WebInputEventResult {
    match result {
        DispatchEventResult::kNotCanceled => WebInputEventResult::kNotHandled,
        DispatchEventResult::kCanceledByEventHandler => WebInputEventResult::kHandledApplication,
        DispatchEventResult::kCanceledByDefaultEventHandler => WebInputEventResult::kHandledSystem,
        DispatchEventResult::kCanceledBeforeDispatch => WebInputEventResult::kHandledSuppressed,
    }
}

// Source: event_handling_util.h:72-77; .cc:115-156
pub fn ShouldDiscardEventTargetingFrame(
    event: &WebInputEvent,
    frame: &FrameDiscardInput<'_>,
    discard_input_events_to_recently_moved_frames: bool,
) -> bool {
    let mut should_discard = false;
    if frame.is_cross_origin_to_outermost_main_frame {
        if frame.needs_occlusion_tracking {
            should_discard = event.GetModifiers() & WebInputEvent::kTargetFrameMovedRecentlyForIOv2
                != 0
                || !frame.view.RectInParentIsStableForIOv2(event.TimeStamp());
        } else if discard_input_events_to_recently_moved_frames {
            should_discard = event.GetModifiers() & WebInputEvent::kTargetFrameMovedRecently != 0
                || !frame.view.RectInParentIsStable(event.TimeStamp());
        }
    }
    if should_discard {
        // Source: event_handling_util.cc:152-153
        // TODO: UseCounter::Count(kDiscardInputEventToMovingIframe).
    }
    should_discard
}
