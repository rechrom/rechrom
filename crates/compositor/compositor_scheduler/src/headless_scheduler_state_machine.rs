// Translation status: complete; owned by compositor_scheduler.
// Copyright 2026 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

use super::{
    scheduler_settings::SchedulerSettings, scheduler_state_machine::SchedulerStateMachine,
};

// Source: cc/scheduler/headless_scheduler_state_machine.h:13-27
pub struct HeadlessSchedulerStateMachine;
impl HeadlessSchedulerStateMachine {
    // Source: cc/scheduler/headless_scheduler_state_machine.cc:12-19
    pub fn new(settings: &SchedulerSettings) -> Self {
        debug_assert!(settings.wait_for_all_pipeline_stages_before_draw);
        Self
    }
    // Source: cc/scheduler/headless_scheduler_state_machine.cc:21-24
    pub(crate) fn CheckShouldDraw(&self, state: &SchedulerStateMachine) -> bool {
        !state.active_tree_is_ready_to_draw_
    }
    // Source: cc/scheduler/headless_scheduler_state_machine.cc:26-30
    pub(crate) fn ShouldPrepareTiles(&self, state: &SchedulerStateMachine) -> bool {
        state.needs_prepare_tiles_
    }
    // Source: cc/scheduler/headless_scheduler_state_machine.cc:32-44
    pub(crate) fn ShouldSubscribeToBeginFrames(&self, state: &SchedulerStateMachine) -> bool {
        state.HasInitializedLayerTreeFrameSink()
    }
    // Source: cc/scheduler/headless_scheduler_state_machine.cc:48-51
    pub(crate) fn CheckShouldBlockDeadlineIndefinitely(
        &self,
        _state: &SchedulerStateMachine,
    ) -> bool {
        false
    }
    // Source: cc/scheduler/headless_scheduler_state_machine.cc:53-74
    pub(crate) fn ShouldTriggerBeginImplFrameDeadlineImmediately(
        &self,
        state: &SchedulerStateMachine,
    ) -> bool {
        if state.ShouldAbortCurrentFrame() && !state.has_pending_tree_ {
            return true;
        }
        if state.IsDrawThrottled() {
            return false;
        }
        if state.processing_animation_worklets_for_active_tree_ != 0 {
            return false;
        }
        true
    }
    // Source: cc/scheduler/headless_scheduler_state_machine.cc:76-78
    pub(crate) fn CheckWillCommit(&self, state: &SchedulerStateMachine) -> bool {
        !state.active_tree_needs_first_draw_
    }
}
