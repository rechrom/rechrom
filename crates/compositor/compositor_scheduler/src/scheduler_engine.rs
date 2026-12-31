//! Scheduling decisions for one impl sequence. Timers, state transitions and
//! client callbacks stay in cc::Scheduler and cc::SchedulerStateMachine.

use crate::{
    headless_scheduler_state_machine::HeadlessSchedulerStateMachine,
    scheduler_host::SchedulerHost,
    scheduler_settings::SchedulerSettings,
    scheduler_state_machine::{
        Action, BeginImplFrameDeadlineMode, BeginImplFrameState, ForcedRedrawOnTimeoutState,
        SchedulerStateMachine,
    },
    slim_scheduler_state_machine::SlimSchedulerStateMachine,
    webview_scheduler_state_machine::WebviewSchedulerStateMachine,
};

/// Decisions are queries. Return a ready action, or NONE to yield. The loop
/// asks again after executing the action and updating the state machine.
// Kept: cc::SchedulerStateMachine action, subscription and deadline decisions.
pub trait ISchedulerEngine {
    fn NextAction(&self, context: SchedulerContext<'_>) -> Action;
    fn ShouldSubscribeToBeginFrames(&self, context: SchedulerContext<'_>) -> bool;
    fn CurrentBeginImplFrameDeadlineMode(
        &self,
        context: SchedulerContext<'_>,
    ) -> BeginImplFrameDeadlineMode;
}

/// Read-only view for a single decision. An engine may delegate any decision
/// to SchedulerEngine with this same borrow, without re-entering itself.
#[derive(Clone, Copy)]
pub struct SchedulerContext<'a> {
    pub(crate) state: &'a SchedulerStateMachine,
}

impl SchedulerContext<'_> {
    pub fn current_frame_number(&self) -> i32 {
        self.state.current_frame_number()
    }
    pub fn begin_impl_frame_state(&self) -> BeginImplFrameState {
        self.state.begin_impl_frame_state()
    }
    pub fn visible(&self) -> bool {
        self.state.visible()
    }
    pub fn has_pending_tree(&self) -> bool {
        self.state.has_pending_tree()
    }
    pub fn needs_redraw(&self) -> bool {
        self.state.needs_redraw()
    }
    pub fn IsDrawThrottled(&self) -> bool {
        self.state.IsDrawThrottled()
    }
    pub fn HasInitializedLayerTreeFrameSink(&self) -> bool {
        self.state.HasInitializedLayerTreeFrameSink()
    }
    pub fn BeginFrameRequiredForAction(&self) -> bool {
        self.state.BeginFrameRequiredForAction()
    }
    pub fn BeginFrameNeededForVideo(&self) -> bool {
        self.state.BeginFrameNeededForVideo()
    }
    pub fn ProactiveBeginFrameWanted(&self) -> bool {
        self.state.ProactiveBeginFrameWanted()
    }
    pub fn ShouldBlockDeadlineIndefinitely(&self) -> bool {
        self.state.ShouldBlockDeadlineIndefinitely()
    }
    pub fn ShouldTriggerBeginImplFrameDeadlineImmediately(&self) -> bool {
        self.state.ShouldTriggerBeginImplFrameDeadlineImmediately()
    }
    pub fn ShouldWaitForScrollEvent(&self) -> bool {
        self.state.ShouldWaitForScrollEvent()
    }
    pub fn ShouldSendBeginMainFrame(&self) -> bool {
        self.state.ShouldSendBeginMainFrame()
    }
    pub fn ShouldRunPostCommit(&self) -> bool {
        self.state.ShouldRunPostCommit()
    }
    pub fn ShouldActivateSyncTree(&self) -> bool {
        self.state.ShouldActivateSyncTree()
    }
    pub fn ShouldCommit(&self) -> bool {
        self.state.ShouldCommit()
    }
    pub fn DrawAction(&self) -> Option<Action> {
        if !self.state.ShouldDraw() {
            None
        } else if self.state.PendingDrawsShouldBeAborted() {
            Some(Action::DRAW_ABORT)
        } else if self.state.forced_redraw_state_ == ForcedRedrawOnTimeoutState::WAITING_FOR_DRAW {
            Some(Action::DRAW_FORCED)
        } else {
            Some(Action::DRAW_IF_POSSIBLE)
        }
    }
    pub fn ShouldPerformImplSideInvalidation(&self) -> bool {
        self.state.ShouldPerformImplSideInvalidation()
    }
    pub fn ShouldPrepareTiles(&self) -> bool {
        self.state.ShouldPrepareTiles()
    }
    pub fn ShouldInvalidateLayerTreeFrameSink(&self) -> bool {
        self.state.ShouldInvalidateLayerTreeFrameSink()
    }
    pub fn ShouldBeginLayerTreeFrameSinkCreation(&self) -> bool {
        self.state.ShouldBeginLayerTreeFrameSinkCreation()
    }
}

/// Chromium's default action order and BeginFrame policy.
pub struct SchedulerEngine;

impl ISchedulerEngine for SchedulerEngine {
    // Source: cc/scheduler/scheduler_state_machine.cc:738-765
    fn NextAction(&self, context: SchedulerContext<'_>) -> Action {
        if let SchedulerMode::Slim(slim) = &context.state.mode_ {
            return slim.NextAction(context.state);
        }
        if context.ShouldSendBeginMainFrame() {
            Action::SEND_BEGIN_MAIN_FRAME
        } else if context.ShouldRunPostCommit() {
            Action::POST_COMMIT
        } else if context.ShouldActivateSyncTree() {
            Action::ACTIVATE_SYNC_TREE
        } else if context.ShouldCommit() {
            Action::COMMIT
        } else if let Some(draw) = context.DrawAction() {
            draw
        } else if context.ShouldPerformImplSideInvalidation() {
            Action::PERFORM_IMPL_SIDE_INVALIDATION
        } else if context.ShouldPrepareTiles() {
            Action::PREPARE_TILES
        } else if context.ShouldInvalidateLayerTreeFrameSink() {
            Action::INVALIDATE_LAYER_TREE_FRAME_SINK
        } else if context.ShouldBeginLayerTreeFrameSinkCreation() {
            Action::BEGIN_LAYER_TREE_FRAME_SINK_CREATION
        } else {
            Action::NONE
        }
    }

    // Source: cc/scheduler/scheduler_state_machine.cc:1179-1191
    fn ShouldSubscribeToBeginFrames(&self, context: SchedulerContext<'_>) -> bool {
        let state = context.state;
        if let SchedulerMode::Headless(headless) = &state.mode_ {
            return headless.ShouldSubscribeToBeginFrames(state);
        }
        context.HasInitializedLayerTreeFrameSink()
            && context.visible()
            && (context.BeginFrameRequiredForAction()
                || context.BeginFrameNeededForVideo()
                || context.ProactiveBeginFrameWanted())
    }

    fn CurrentBeginImplFrameDeadlineMode(
        &self,
        context: SchedulerContext<'_>,
    ) -> BeginImplFrameDeadlineMode {
        let state = context.state;
        if let SchedulerMode::Webview(webview) = &state.mode_ {
            return webview.CurrentBeginImplFrameDeadlineMode(state);
        }
        // Source: cc/scheduler/scheduler_state_machine.cc:1336-1365
        use BeginImplFrameDeadlineMode as Deadline;
        let deadline = if state.settings_.using_synchronous_renderer_compositor
            || context.begin_impl_frame_state() != BeginImplFrameState::INSIDE_BEGIN_FRAME
        {
            Deadline::NONE
        } else if context.ShouldBlockDeadlineIndefinitely() {
            Deadline::BLOCKED
        } else if context.ShouldTriggerBeginImplFrameDeadlineImmediately() {
            if context.ShouldWaitForScrollEvent() {
                Deadline::WAIT_FOR_SCROLL
            } else {
                Deadline::IMMEDIATE
            }
        } else if context.needs_redraw() {
            Deadline::REGULAR
        } else {
            Deadline::LATE
        };
        match &state.mode_ {
            SchedulerMode::Slim(slim) => slim.CurrentBeginImplFrameDeadlineMode(deadline),
            _ => deadline,
        }
    }
}

// Per-host state, including Slim's issued actions, is reset on reattachment
// even when the embedding retains the same scheduler engine.
pub(crate) enum SchedulerMode {
    Classic,
    Headless(HeadlessSchedulerStateMachine),
    Webview(WebviewSchedulerStateMachine),
    Slim(SlimSchedulerStateMachine),
}

impl SchedulerMode {
    // Source: cc/scheduler/scheduler.cc:66-77
    pub(crate) fn new(settings: &SchedulerSettings, host: &dyn SchedulerHost) -> Self {
        if settings.wait_for_all_pipeline_stages_before_draw {
            Self::Headless(HeadlessSchedulerStateMachine::new(settings))
        } else if settings.using_synchronous_renderer_compositor
            && host.WebviewSchedulerStateMachineEnabled()
        {
            Self::Webview(WebviewSchedulerStateMachine::new(settings))
        } else if host.SlimSchedulerEnabled() && !settings.single_threaded_proxy {
            Self::Slim(SlimSchedulerStateMachine::new(settings))
        } else {
            Self::Classic
        }
    }
}
