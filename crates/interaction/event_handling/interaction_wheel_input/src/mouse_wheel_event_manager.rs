// Copyright 2017 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/input/mouse_wheel_event_manager.cc:41-125
use super::{IWheelInputEngine, WebInputEventResult, WheelInput};
use interaction_input::public::common::input::web_mouse_wheel_event::WebMouseWheelEvent;

pub struct WheelInputEngine;

impl IWheelInputEngine for WheelInputEngine {
    fn HandleInput(&self, input: &WheelInput<'_>) -> WebInputEventResult {
        if !input.HasLayoutView() {
            return WebInputEventResult::kNotHandled;
        }
        let event = input.Event();
        let ended = WebMouseWheelEvent::kPhaseEnded.0 | WebMouseWheelEvent::kPhaseCancelled.0;
        if (event.phase.0 | event.momentum_phase.0) & ended != 0 {
            input.ClearTarget();
            return WebInputEventResult::kNotHandled;
        }

        if !input.UsePointerLockedTarget() {
            let started = WebMouseWheelEvent::kPhaseBegan.0 | WebMouseWheelEvent::kPhaseMayBegin.0;
            let phaseless = event.phase == WebMouseWheelEvent::kPhaseNone
                && event.momentum_phase == WebMouseWheelEvent::kPhaseNone;
            if event.phase.0 & started != 0 || !input.HasTarget() || phaseless {
                input.HitTestTarget();
            }
        }

        // A child owns the acknowledgement even when it returns NotHandled.
        if let Some(result) = input.HandleSubframe() {
            return result;
        }
        if event.phase == WebMouseWheelEvent::kPhaseMayBegin {
            input.FadeInChainedScrollbarsAndDeferFadeOut();
            return WebInputEventResult::kNotHandled;
        }
        input.FadeOutScrollbarsIfNeeded();
        input.DispatchToTarget()
    }
}
