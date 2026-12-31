// Copyright 2011 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

//! Port of a focused set of cc/scheduler/scheduler_state_machine_unittest.cc
//! cases (Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). The test
//! `StateMachine` reaches the protected state fields as the C++ subclass does,
//! so it lives inside the crate.

// layout_style declares untranslated symbols that layout_base provides at
// link time (compositor_tree -> paint_artifact -> paint_input_types).

use layout_base as _;
use crate::{
    begin_frame::{BeginFrameArgs, BeginFrameArgsType, BeginFrameId},
    commit_earlyout_reason::CommitEarlyOutReason,
    draw_result::DrawResult,
    scheduler_settings::SchedulerSettings,
    scheduler_state_machine::{
        Action, BeginImplFrameDeadlineMode, BeginImplFrameState, BeginMainFrameState,
        LayerTreeFrameSinkState, SchedulerStateMachine,
    },
    services::{SchedulerFeatures, SchedulerServices, SchedulerTraceEvent},
    TimeDelta, TimeTicks,
};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

// Test embedder service: every feature at its Chromium default (disabled), no
// tracing, no metric sampling.
struct TestSchedulerServices;

impl SchedulerServices for TestSchedulerServices {
    fn trace_track_id(&self) -> u64 {
        1
    }
    fn features(&self) -> SchedulerFeatures {
        SchedulerFeatures {
            is_android: false,
            is_desktop_android: false,
            is_eligible_for_throttle_main_frame_to_60hz: false,
            kThrottleMainFrameTo60HzDesktopAndroid: false,
            kThrottleMainFrameTo60HzWebView: false,
            kThrottleMainFrameTo60Hz: false,
            kThrottleRepeatedNoDamageFrames: false,
            kThrottleRepeatedNoDamageFramesThreshold1: 1,
            kThrottleRepeatedNoDamageFramesThreshold2: 1,
            kThrottleRepeatedNoDamageFramesIntervalFactor1: 1,
            kThrottleRepeatedNoDamageFramesIntervalFactor2: 1,
            kHighFramerateRequestFromClient: false,
            kNoCompositorFrameAcks: false,
        }
    }
    fn SetIsEligibleForThrottleMainFrameTo60Hz(&self, _eligible: bool) {}
    fn tracing_enabled(&self, _category: &'static str) -> bool {
        false
    }
    fn Trace(&self, _event: SchedulerTraceEvent) {}
    fn ShouldRecordSubsampledMetric(&self, _probability: f64) -> bool {
        false
    }
    fn HistogramBoolean(&self, _name: &'static str, _value: bool) {}
    fn Diagnostic(&self, _message: &'static str, _count: u32) {}
}

// base::Hertz(60).
const kHertz60: TimeDelta = TimeDelta::Microseconds(1_000_000 / 60);

const kAnimateOnly: bool = false;

const all_begin_impl_frame_states: [BeginImplFrameState; 3] = [
    BeginImplFrameState::IDLE,
    BeginImplFrameState::INSIDE_BEGIN_FRAME,
    BeginImplFrameState::INSIDE_DEADLINE,
];

const begin_main_frame_states: [BeginMainFrameState; 3] = [
    BeginMainFrameState::IDLE,
    BeginMainFrameState::SENT,
    BeginMainFrameState::READY_TO_COMMIT,
];

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:155-271
// Exposes the protected state fields of the SchedulerStateMachine for testing.
struct StateMachine {
    sm: SchedulerStateMachine,
    draw_result_for_test_: DrawResult,
    next_begin_frame_number_: u64,
    now_ticks_: TimeTicks,
}

impl Deref for StateMachine {
    type Target = SchedulerStateMachine;
    fn deref(&self) -> &SchedulerStateMachine {
        &self.sm
    }
}

impl DerefMut for StateMachine {
    fn deref_mut(&mut self) -> &mut SchedulerStateMachine {
        &mut self.sm
    }
}

impl StateMachine {
    fn new(scheduler_settings: &SchedulerSettings) -> Self {
        Self {
            sm: SchedulerStateMachine::new(
                scheduler_settings,
                Arc::new(TestSchedulerServices),
                std::rc::Rc::new(crate::scheduler_engine::SchedulerEngine),
                crate::scheduler_engine::SchedulerMode::Classic,
            ),
            draw_result_for_test_: DrawResult::kSuccess,
            next_begin_frame_number_: BeginFrameArgs::kStartingFrameNumber,
            now_ticks_: TimeTicks::default(),
        }
    }

    fn CreateAndInitializeLayerTreeFrameSinkWithActivatedCommit(&mut self) {
        self.sm.DidCreateAndInitializeLayerTreeFrameSink();
        self.sm.layer_tree_frame_sink_state_ = LayerTreeFrameSinkState::ACTIVE;
    }

    fn IssueNextBeginImplFrame(&mut self) {
        let sequence_number = self.next_begin_frame_number_;
        self.next_begin_frame_number_ += 1;
        self.IssueBeginImplFrame(sequence_number);
    }

    // viz::BeginFrameArgs::Create(BEGINFRAME_FROM_HERE, 0, sequence_number,
    // now, now + Hertz(60), Hertz(60), NORMAL).
    fn IssueBeginImplFrame(&mut self, sequence_number: u64) {
        let mut args = BeginFrameArgs::default();
        args.frame_id = BeginFrameId {
            source_id: 0,
            sequence_number,
        };
        args.frame_time = self.now_ticks_;
        args.deadline = self.now_ticks_ + kHertz60;
        args.interval = kHertz60;
        args.type_ = BeginFrameArgsType::NORMAL;
        args.animate_only = kAnimateOnly;
        self.sm.OnBeginImplFrame(&args);
    }

    fn AdvanceTimeBy(&mut self, delta: TimeDelta) {
        self.now_ticks_ += delta;
    }

    fn SetBeginMainFrameState(&mut self, cs: BeginMainFrameState) {
        self.sm.begin_main_frame_state_ = cs;
    }
    fn GetBeginMainFrameState(&self) -> BeginMainFrameState {
        self.sm.begin_main_frame_state_
    }

    fn SetBeginImplFrameState(&mut self, bifs: BeginImplFrameState) {
        self.sm.begin_impl_frame_state_ = bifs;
    }

    fn SetNeedsBeginMainFrameForTest(&mut self, needs_begin_main_frame: bool) {
        self.sm.needs_begin_main_frame_ = needs_begin_main_frame;
    }

    fn NeedsCommit(&self) -> bool {
        self.sm.needs_begin_main_frame_
    }

    // The C++ test overloads SetNeedsOneBeginImplFrame(bool) and
    // SetNeedsRedraw(bool) to write the fields directly.
    fn SetNeedsOneBeginImplFrameForTest(&mut self, needs_frame: bool) {
        self.sm.needs_one_begin_impl_frame_ = needs_frame;
    }
    fn SetNeedsRedrawForTest(&mut self, needs_redraw: bool) {
        self.sm.needs_redraw_ = needs_redraw;
    }

    fn SetDrawResultForTest(&mut self, draw_result: DrawResult) {
        self.draw_result_for_test_ = draw_result;
    }

    fn SetActiveTreeNeedsFirstDraw(&mut self, needs_first_draw: bool) {
        self.sm.active_tree_needs_first_draw_ = needs_first_draw;
    }

    // Chromium's override skips the ack under features::kNoCompositorFrameAcks,
    // which the test services leave disabled.
    fn DidReceiveCompositorFrameAckForTest(&mut self) {
        if !self.sm.services_.features().kNoCompositorFrameAcks {
            self.sm.DidReceiveCompositorFrameAck();
        }
    }
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:273-327
fn PerformAction(sm: &mut StateMachine, action: Action) {
    match action {
        Action::NONE => {}
        Action::ACTIVATE_SYNC_TREE => sm.WillActivate(),
        Action::SEND_BEGIN_MAIN_FRAME => sm.WillSendBeginMainFrame(),
        Action::COMMIT => {
            let commit_has_no_updates = false;
            sm.WillCommit(commit_has_no_updates);
            sm.DidCommit();
        }
        Action::POST_COMMIT => sm.DidPostCommit(),
        Action::DRAW_FORCED | Action::DRAW_IF_POSSIBLE => {
            sm.WillDraw();
            let result = sm.draw_result_for_test_;
            sm.DidDraw(result);
        }
        Action::DRAW_ABORT => sm.AbortDraw(),
        Action::BEGIN_LAYER_TREE_FRAME_SINK_CREATION => sm.WillBeginLayerTreeFrameSinkCreation(),
        Action::PREPARE_TILES => sm.WillPrepareTiles(),
        Action::INVALIDATE_LAYER_TREE_FRAME_SINK => sm.WillInvalidateLayerTreeFrameSink(),
        Action::PERFORM_IMPL_SIDE_INVALIDATION => sm.WillPerformImplSideInvalidation(),
    }
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:56-69
// EXPECT_ACTION_UPDATE_STATE.
#[track_caller]
fn ExpectActionUpdateState(state: &mut StateMachine, action: Action) {
    assert_eq!(state.NextAction(), action);
    if action == Action::DRAW_IF_POSSIBLE || action == Action::DRAW_FORCED {
        assert_eq!(state.begin_impl_frame_state(), BeginImplFrameState::INSIDE_DEADLINE);
    }
    PerformAction(state, action);
    if action == Action::NONE && state.begin_impl_frame_state() == BeginImplFrameState::INSIDE_DEADLINE
    {
        state.OnBeginImplFrameIdle();
    }
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:71-77 SET_UP_STATE.
#[track_caller]
fn SetUpState(state: &mut StateMachine) {
    state.SetVisible(true);
    ExpectActionUpdateState(state, Action::BEGIN_LAYER_TREE_FRAME_SINK_CREATION);
    ExpectActionUpdateState(state, Action::NONE);
    state.CreateAndInitializeLayerTreeFrameSinkWithActivatedCommit();
    state.SetCanDraw(true);
}

// Visible, frame sink created, but SetCanDraw not called (the SET_UP_STATE
// prefix several tests spell out).
#[track_caller]
fn SetUpVisibleWithFrameSink(state: &mut StateMachine) {
    state.SetVisible(true);
    ExpectActionUpdateState(state, Action::BEGIN_LAYER_TREE_FRAME_SINK_CREATION);
    ExpectActionUpdateState(state, Action::NONE);
    state.CreateAndInitializeLayerTreeFrameSinkWithActivatedCommit();
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:329-377
#[test]
fn BeginFrameNeeded() {
    let default_scheduler_settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&default_scheduler_settings);
    SetUpVisibleWithFrameSink(&mut state);
    state.SetBeginMainFrameState(BeginMainFrameState::IDLE);

    // Don't request BeginFrames if we are idle.
    state.SetNeedsRedrawForTest(false);
    state.SetNeedsOneBeginImplFrameForTest(false);
    assert!(!state.BeginFrameNeeded());

    // Request BeginFrames if we one is needed.
    state.SetNeedsRedrawForTest(false);
    state.SetNeedsOneBeginImplFrameForTest(true);
    assert!(state.BeginFrameNeeded());

    // Request BeginFrames if we are ready to draw.
    state.SetVisible(true);
    state.SetNeedsRedrawForTest(true);
    state.SetNeedsOneBeginImplFrameForTest(false);
    assert!(state.BeginFrameNeeded());

    // Don't background tick for needs_redraw.
    state.SetVisible(false);
    state.SetNeedsRedrawForTest(true);
    state.SetNeedsOneBeginImplFrameForTest(false);
    assert!(!state.BeginFrameNeeded());

    // Proactively request BeginFrames when commit is pending.
    state.SetVisible(true);
    state.SetNeedsRedrawForTest(false);
    state.SetNeedsOneBeginImplFrameForTest(false);
    state.SetNeedsBeginMainFrameForTest(true);
    assert!(state.BeginFrameNeeded());

    // Don't request BeginFrames when commit is pending if
    // we are currently deferring commits.
    state.SetVisible(true);
    state.SetNeedsRedrawForTest(false);
    state.SetNeedsOneBeginImplFrameForTest(false);
    state.SetNeedsBeginMainFrameForTest(true);
    state.SetDeferBeginMainFrame(true);
    assert!(!state.BeginFrameNeeded());
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:379-411
#[test]
fn BeginMainFrameIsHighestPriorityAction() {
    let mut default_scheduler_settings = SchedulerSettings::default();
    default_scheduler_settings.main_frame_before_activation_enabled = true;
    let mut state = StateMachine::new(&default_scheduler_settings);
    SetUpState(&mut state);
    state.SetNeedsBeginMainFrame(false, false);
    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::SEND_BEGIN_MAIN_FRAME);
    state.NotifyReadyToCommit();
    ExpectActionUpdateState(&mut state, Action::COMMIT);
    ExpectActionUpdateState(&mut state, Action::POST_COMMIT);
    state.NotifyReadyToActivate();
    assert_eq!(state.NextAction(), Action::ACTIVATE_SYNC_TREE);

    // Still need to active, but sending BMF takes priority.
    state.SetNeedsBeginMainFrame(false, false);
    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::SEND_BEGIN_MAIN_FRAME);
    ExpectActionUpdateState(&mut state, Action::ACTIVATE_SYNC_TREE);

    state.NotifyReadyToCommit();
    ExpectActionUpdateState(&mut state, Action::COMMIT);
    ExpectActionUpdateState(&mut state, Action::POST_COMMIT);
    state.OnBeginImplFrameDeadline();
    assert_eq!(state.NextAction(), Action::DRAW_IF_POSSIBLE);

    // Still need to draw, but sending BMF takes priority.
    state.SetNeedsBeginMainFrame(false, false);
    state.IssueNextBeginImplFrame();
    assert_eq!(state.NextAction(), Action::SEND_BEGIN_MAIN_FRAME);
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:827-861
#[test]
fn TestFailedDrawIsRetriedInNextBeginImplFrame() {
    let default_scheduler_settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&default_scheduler_settings);
    SetUpState(&mut state);

    // Start a draw.
    state.SetNeedsRedrawForTest(true);
    assert!(state.BeginFrameNeeded());
    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::NONE);
    state.OnBeginImplFrameDeadline();
    assert!(state.RedrawPending());
    state.SetDrawResultForTest(DrawResult::kAbortedCheckerboardAnimations);
    ExpectActionUpdateState(&mut state, Action::DRAW_IF_POSSIBLE);

    // Failing the draw for animation checkerboards makes us require a commit.
    ExpectActionUpdateState(&mut state, Action::SEND_BEGIN_MAIN_FRAME);
    ExpectActionUpdateState(&mut state, Action::NONE);
    assert!(state.RedrawPending());

    // We should not be trying to draw again now, but we have a commit pending.
    assert!(state.BeginFrameNeeded());
    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::NONE);

    // We should try to draw again at the end of the next BeginImplFrame on
    // the impl thread.
    state.OnBeginImplFrameDeadline();
    state.SetDrawResultForTest(DrawResult::kSuccess);
    ExpectActionUpdateState(&mut state, Action::DRAW_IF_POSSIBLE);
    state.DidSubmitCompositorFrame();
    state.DidReceiveCompositorFrameAckForTest();
    ExpectActionUpdateState(&mut state, Action::NONE);
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:863-897
#[test]
fn TestDoestDrawTwiceInSameFrame() {
    let default_scheduler_settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&default_scheduler_settings);
    SetUpState(&mut state);
    state.SetNeedsRedrawForTest(true);

    // Draw the first frame.
    assert!(state.BeginFrameNeeded());
    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::NONE);

    state.OnBeginImplFrameDeadline();
    ExpectActionUpdateState(&mut state, Action::DRAW_IF_POSSIBLE);
    state.DidSubmitCompositorFrame();
    state.DidReceiveCompositorFrameAckForTest();
    ExpectActionUpdateState(&mut state, Action::NONE);

    // Before the next BeginImplFrame, set needs redraw again.
    // This should not redraw until the next BeginImplFrame.
    state.SetNeedsRedrawForTest(true);
    ExpectActionUpdateState(&mut state, Action::NONE);

    // Move to another frame. This should now draw.
    assert!(state.BeginFrameNeeded());
    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::NONE);
    state.OnBeginImplFrameDeadline();
    ExpectActionUpdateState(&mut state, Action::DRAW_IF_POSSIBLE);
    state.DidSubmitCompositorFrame();
    state.DidReceiveCompositorFrameAckForTest();
    ExpectActionUpdateState(&mut state, Action::NONE);

    // We just submitted, so we should proactively request another
    // BeginImplFrame.
    assert!(state.BeginFrameNeeded());
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:899-961
#[test]
fn TestNextActionDrawsOnBeginImplFrame() {
    let default_scheduler_settings = SchedulerSettings::default();

    // When not in BeginImplFrame deadline, or in BeginImplFrame deadline
    // but not visible, don't draw.
    for main_frame_state in begin_main_frame_states {
        for impl_frame_state in all_begin_impl_frame_states {
            let mut state = StateMachine::new(&default_scheduler_settings);
            SetUpVisibleWithFrameSink(&mut state);
            state.SetBeginMainFrameState(main_frame_state);
            state.SetBeginImplFrameState(impl_frame_state);
            let visible = impl_frame_state != BeginImplFrameState::INSIDE_DEADLINE;
            state.SetVisible(visible);

            // Case 1: needs_begin_main_frame=false
            assert_ne!(Action::DRAW_IF_POSSIBLE, state.NextAction());

            // Case 2: needs_begin_main_frame=true
            state.SetNeedsBeginMainFrame(false, false);
            assert_ne!(Action::DRAW_IF_POSSIBLE, state.NextAction());
        }
    }

    // When in BeginImplFrame deadline we should always draw for SetNeedsRedraw
    // except if we're ready to commit, in which case we expect a commit first.
    for main_frame_state in begin_main_frame_states {
        let mut state = StateMachine::new(&default_scheduler_settings);
        SetUpVisibleWithFrameSink(&mut state);
        state.SetCanDraw(true);
        state.SetBeginMainFrameState(main_frame_state);
        state.SetBeginImplFrameState(BeginImplFrameState::INSIDE_DEADLINE);

        state.SetNeedsRedrawForTest(true);

        let expected_action = if main_frame_state == BeginMainFrameState::READY_TO_COMMIT {
            Action::COMMIT
        } else {
            Action::DRAW_IF_POSSIBLE
        };

        // Case 1: needs_begin_main_frame=false.
        assert_eq!(state.NextAction(), expected_action);

        // Case 2: needs_begin_main_frame=true.
        state.SetNeedsBeginMainFrame(false, false);
        assert_eq!(state.NextAction(), expected_action);
    }
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:963-993
#[test]
fn TestNoBeginMainFrameStatesRedrawWhenInvisible() {
    let default_scheduler_settings = SchedulerSettings::default();

    for main_frame_state in begin_main_frame_states {
        // There shouldn't be any drawing regardless of BeginImplFrame.
        for j in 0..2 {
            let mut state = StateMachine::new(&default_scheduler_settings);
            SetUpVisibleWithFrameSink(&mut state);
            state.SetBeginMainFrameState(main_frame_state);
            state.SetVisible(false);
            state.SetNeedsRedrawForTest(true);
            if j == 1 {
                state.SetBeginImplFrameState(BeginImplFrameState::INSIDE_DEADLINE);
            }

            // Case 1: needs_begin_main_frame=false.
            assert_ne!(Action::DRAW_IF_POSSIBLE, state.NextAction());

            // Case 2: needs_begin_main_frame=true.
            state.SetNeedsBeginMainFrame(false, false);
            assert_ne!(Action::DRAW_IF_POSSIBLE, state.NextAction());
        }
    }
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:1020-1047
#[test]
fn TestCanRedrawWithWaitingForFirstDrawMakesProgress() {
    let default_scheduler_settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&default_scheduler_settings);
    SetUpVisibleWithFrameSink(&mut state);

    state.SetActiveTreeNeedsFirstDraw(true);
    state.SetNeedsBeginMainFrame(false, false);
    state.SetNeedsRedrawForTest(true);
    state.SetCanDraw(false);
    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::SEND_BEGIN_MAIN_FRAME);
    ExpectActionUpdateState(&mut state, Action::DRAW_ABORT);
    ExpectActionUpdateState(&mut state, Action::NONE);
    state.NotifyReadyToCommit();
    ExpectActionUpdateState(&mut state, Action::COMMIT);
    ExpectActionUpdateState(&mut state, Action::POST_COMMIT);
    state.NotifyReadyToActivate();
    ExpectActionUpdateState(&mut state, Action::ACTIVATE_SYNC_TREE);
    state.OnBeginImplFrameDeadline();
    ExpectActionUpdateState(&mut state, Action::DRAW_ABORT);
    ExpectActionUpdateState(&mut state, Action::NONE);
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:1049-1108
#[test]
fn TestSetNeedsBeginMainFrameIsNotLost() {
    let scheduler_settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&scheduler_settings);
    SetUpState(&mut state);
    state.SetNeedsBeginMainFrame(false, false);

    assert!(state.BeginFrameNeeded());

    // Begin the frame.
    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::SEND_BEGIN_MAIN_FRAME);
    assert_eq!(state.GetBeginMainFrameState(), BeginMainFrameState::SENT);

    // Now, while the frame is in progress, set another commit.
    state.SetNeedsBeginMainFrame(false, false);
    assert!(state.NeedsCommit());

    // Let the frame finish.
    state.NotifyReadyToCommit();
    assert_eq!(state.GetBeginMainFrameState(), BeginMainFrameState::READY_TO_COMMIT);

    // Expect to commit regardless of BeginImplFrame state.
    assert_eq!(state.begin_impl_frame_state(), BeginImplFrameState::INSIDE_BEGIN_FRAME);
    assert_eq!(state.NextAction(), Action::COMMIT);

    state.OnBeginImplFrameDeadline();
    assert_eq!(state.begin_impl_frame_state(), BeginImplFrameState::INSIDE_DEADLINE);
    assert_eq!(state.NextAction(), Action::COMMIT);

    state.OnBeginImplFrameIdle();
    assert_eq!(state.begin_impl_frame_state(), BeginImplFrameState::IDLE);
    assert_eq!(state.NextAction(), Action::COMMIT);

    state.IssueNextBeginImplFrame();
    assert_eq!(state.begin_impl_frame_state(), BeginImplFrameState::INSIDE_BEGIN_FRAME);
    assert_eq!(state.NextAction(), Action::COMMIT);

    // Finish the commit and activate, then make sure we start the next commit
    // immediately and draw on the next BeginImplFrame.
    ExpectActionUpdateState(&mut state, Action::COMMIT);
    ExpectActionUpdateState(&mut state, Action::POST_COMMIT);
    state.NotifyReadyToActivate();
    ExpectActionUpdateState(&mut state, Action::ACTIVATE_SYNC_TREE);
    ExpectActionUpdateState(&mut state, Action::SEND_BEGIN_MAIN_FRAME);
    ExpectActionUpdateState(&mut state, Action::NONE);

    state.OnBeginImplFrameDeadline();

    assert!(state.active_tree_needs_first_draw());
    ExpectActionUpdateState(&mut state, Action::DRAW_IF_POSSIBLE);
    state.DidSubmitCompositorFrame();
    state.DidReceiveCompositorFrameAckForTest();
    ExpectActionUpdateState(&mut state, Action::NONE);
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:1110-1150
#[test]
fn TestFullCycle() {
    let default_scheduler_settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&default_scheduler_settings);
    SetUpState(&mut state);

    // Start clean and set commit.
    state.SetNeedsBeginMainFrame(false, false);

    // Begin the frame.
    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::SEND_BEGIN_MAIN_FRAME);
    assert_eq!(state.GetBeginMainFrameState(), BeginMainFrameState::SENT);
    assert!(!state.NeedsCommit());
    ExpectActionUpdateState(&mut state, Action::NONE);

    // Tell the scheduler the frame finished.
    state.NotifyReadyToCommit();
    assert_eq!(state.GetBeginMainFrameState(), BeginMainFrameState::READY_TO_COMMIT);

    // Commit.
    ExpectActionUpdateState(&mut state, Action::COMMIT);
    ExpectActionUpdateState(&mut state, Action::POST_COMMIT);

    // Activate.
    state.NotifyReadyToActivate();
    ExpectActionUpdateState(&mut state, Action::ACTIVATE_SYNC_TREE);
    assert!(state.active_tree_needs_first_draw());
    assert!(state.needs_redraw());

    // Expect to do nothing until BeginImplFrame deadline
    ExpectActionUpdateState(&mut state, Action::NONE);

    // At BeginImplFrame deadline, draw.
    state.OnBeginImplFrameDeadline();
    ExpectActionUpdateState(&mut state, Action::DRAW_IF_POSSIBLE);
    state.DidSubmitCompositorFrame();
    state.DidReceiveCompositorFrameAckForTest();

    // Should be synchronized, no draw needed, no action needed.
    ExpectActionUpdateState(&mut state, Action::NONE);
    assert_eq!(state.GetBeginMainFrameState(), BeginMainFrameState::IDLE);
    assert!(!state.needs_redraw());
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:1152-1204
// RunOneFrameAndReturnWhetherMainFrameIsIssued, the fast path half: a
// BeginMainFrame sent inside the BeginImplFrame uses the LATE deadline, and a
// redraw-only frame uses the IMMEDIATE one.
#[test]
fn RunOneFrameDeadlineModes() {
    let default_scheduler_settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&default_scheduler_settings);
    SetUpState(&mut state);
    state.AdvanceTimeBy(TimeDelta::Seconds(1280)); // Start at an arbitrary point.

    // Frame with a BeginMainFrame.
    state.SetNeedsBeginMainFrame(false, false);
    state.IssueNextBeginImplFrame();
    assert!(state.ShouldSendBeginMainFrame());
    ExpectActionUpdateState(&mut state, Action::SEND_BEGIN_MAIN_FRAME);
    assert_eq!(state.GetBeginMainFrameState(), BeginMainFrameState::SENT);
    assert_eq!(
        BeginImplFrameDeadlineMode::LATE,
        state.CurrentBeginImplFrameDeadlineMode()
    );
    assert!(!state.NeedsCommit());
    ExpectActionUpdateState(&mut state, Action::NONE);
    state.NotifyReadyToCommit();
    ExpectActionUpdateState(&mut state, Action::COMMIT);
    ExpectActionUpdateState(&mut state, Action::POST_COMMIT);
    state.NotifyReadyToActivate();
    ExpectActionUpdateState(&mut state, Action::ACTIVATE_SYNC_TREE);
    ExpectActionUpdateState(&mut state, Action::NONE);
    state.OnBeginImplFrameDeadline();
    ExpectActionUpdateState(&mut state, Action::DRAW_IF_POSSIBLE);
    state.DidSubmitCompositorFrame();
    state.DidReceiveCompositorFrameAckForTest();
    ExpectActionUpdateState(&mut state, Action::NONE);
    assert!(!state.needs_redraw());
    state.AdvanceTimeBy(kHertz60);

    // Redraw-only frame.
    state.IssueNextBeginImplFrame();
    assert!(!state.ShouldSendBeginMainFrame());
    state.SetNeedsRedrawForTest(true);
    assert_eq!(
        BeginImplFrameDeadlineMode::IMMEDIATE,
        state.CurrentBeginImplFrameDeadlineMode()
    );
    ExpectActionUpdateState(&mut state, Action::NONE);
    state.OnBeginImplFrameDeadline();
    ExpectActionUpdateState(&mut state, Action::DRAW_IF_POSSIBLE);
    state.DidSubmitCompositorFrame();
    state.DidReceiveCompositorFrameAckForTest();
    ExpectActionUpdateState(&mut state, Action::NONE);
    assert_eq!(state.GetBeginMainFrameState(), BeginMainFrameState::IDLE);
    assert!(!state.needs_redraw());
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:1690-1741
#[test]
fn TestFullCycleWithCommitRequestInbetween() {
    let default_scheduler_settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&default_scheduler_settings);
    SetUpState(&mut state);

    // Start clean and set commit.
    state.SetNeedsBeginMainFrame(false, false);

    // Begin the frame.
    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::SEND_BEGIN_MAIN_FRAME);
    assert_eq!(state.GetBeginMainFrameState(), BeginMainFrameState::SENT);
    assert!(!state.NeedsCommit());
    ExpectActionUpdateState(&mut state, Action::NONE);

    // Request another commit while the commit is in flight.
    state.SetNeedsBeginMainFrame(false, false);
    ExpectActionUpdateState(&mut state, Action::NONE);

    // Tell the scheduler the frame finished.
    state.NotifyReadyToCommit();
    assert_eq!(state.GetBeginMainFrameState(), BeginMainFrameState::READY_TO_COMMIT);

    // First commit and activate.
    ExpectActionUpdateState(&mut state, Action::COMMIT);
    ExpectActionUpdateState(&mut state, Action::POST_COMMIT);
    state.NotifyReadyToActivate();
    ExpectActionUpdateState(&mut state, Action::ACTIVATE_SYNC_TREE);
    assert!(state.active_tree_needs_first_draw());
    assert!(state.needs_redraw());

    // Expect to do nothing until BeginImplFrame deadline.
    ExpectActionUpdateState(&mut state, Action::NONE);

    // At BeginImplFrame deadline, draw.
    state.OnBeginImplFrameDeadline();
    ExpectActionUpdateState(&mut state, Action::DRAW_IF_POSSIBLE);
    state.DidSubmitCompositorFrame();
    state.DidReceiveCompositorFrameAckForTest();

    // Should be synchronized, no draw needed, no action needed.
    ExpectActionUpdateState(&mut state, Action::NONE);
    assert_eq!(state.GetBeginMainFrameState(), BeginMainFrameState::IDLE);
    assert!(!state.needs_redraw());

    // Next BeginImplFrame should initiate second commit.
    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::SEND_BEGIN_MAIN_FRAME);
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:1743-1755
#[test]
fn TestNoRequestCommitWhenInvisible() {
    let default_scheduler_settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&default_scheduler_settings);
    SetUpVisibleWithFrameSink(&mut state);
    state.SetVisible(false);
    state.SetNeedsBeginMainFrame(false, false);
    assert!(!state.CouldSendBeginMainFrame());
    ExpectActionUpdateState(&mut state, Action::NONE);
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:1771-1788
#[test]
fn TestNoRequestLayerTreeFrameSinkWhenInvisible() {
    let default_scheduler_settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&default_scheduler_settings);
    // We should not request a LayerTreeFrameSink when we are still invisible.
    ExpectActionUpdateState(&mut state, Action::NONE);
    SetUpVisibleWithFrameSink(&mut state);
    state.SetVisible(false);
    state.DidLoseLayerTreeFrameSink();
    state.SetNeedsBeginMainFrame(false, false);
    ExpectActionUpdateState(&mut state, Action::NONE);
    state.SetVisible(true);
    ExpectActionUpdateState(&mut state, Action::BEGIN_LAYER_TREE_FRAME_SINK_CREATION);

    // In Slim, observing the pending request must not consume it. Only the
    // executor can mark it issued, even with scheduler tracing enabled.
    let mut slim = StateMachine::new(&default_scheduler_settings);
    slim.sm.mode_ = crate::scheduler_engine::SchedulerMode::Slim(
        crate::slim_scheduler_state_machine::SlimSchedulerStateMachine::new(&default_scheduler_settings),
    );
    slim.SetVisible(true);
    let action = slim.NextAction();
    assert_eq!(action, Action::BEGIN_LAYER_TREE_FRAME_SINK_CREATION);
    assert_eq!(slim.TakeNextAction(), action);
    slim.AsProtozeroInto(&mut crate::services::SchedulerStateTrace::default(), action);
    assert_eq!(slim.NextAction(), Action::NONE);
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:1790-1842
// See ProxyMain::BeginMainFrame "EarlyOut_NotVisible" /
// "EarlyOut_LayerTreeFrameSinkLost" cases.
#[test]
fn TestAbortBeginMainFrameBecauseInvisible() {
    let default_scheduler_settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&default_scheduler_settings);
    SetUpState(&mut state);

    // Start clean and set commit.
    state.SetNeedsBeginMainFrame(false, false);

    // Begin the frame while visible.
    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::SEND_BEGIN_MAIN_FRAME);
    assert_eq!(state.GetBeginMainFrameState(), BeginMainFrameState::SENT);
    assert!(!state.NeedsCommit());
    ExpectActionUpdateState(&mut state, Action::NONE);

    // Become invisible and abort BeginMainFrame.
    state.SetVisible(false);
    state.BeginMainFrameAborted(CommitEarlyOutReason::kAbortedNotVisible);

    // NeedsCommit should now be true again because we never actually did a
    // commit.
    assert!(state.NeedsCommit());

    // We should now be back in the idle state as if we never started the frame.
    assert_eq!(state.GetBeginMainFrameState(), BeginMainFrameState::IDLE);
    ExpectActionUpdateState(&mut state, Action::NONE);

    // We shouldn't do anything on the BeginImplFrame deadline.
    state.OnBeginImplFrameDeadline();
    ExpectActionUpdateState(&mut state, Action::NONE);

    // Become visible again.
    state.SetVisible(true);

    // Although we have aborted on this frame and haven't cancelled the commit
    // (i.e. need another), don't send another BeginMainFrame yet.
    assert_eq!(state.GetBeginMainFrameState(), BeginMainFrameState::IDLE);
    assert_eq!(state.NextAction(), Action::NONE);
    assert!(state.NeedsCommit());

    // Start a new frame.
    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::SEND_BEGIN_MAIN_FRAME);

    // We should be starting the commit now.
    assert_eq!(state.GetBeginMainFrameState(), BeginMainFrameState::SENT);
    ExpectActionUpdateState(&mut state, Action::NONE);
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:1843-1889
// See ProxyMain::BeginMainFrame "EarlyOut_NoUpdates" case.
#[test]
fn TestAbortBeginMainFrameBecauseCommitNotNeeded() {
    let default_scheduler_settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&default_scheduler_settings);
    state.SetVisible(true);
    ExpectActionUpdateState(&mut state, Action::BEGIN_LAYER_TREE_FRAME_SINK_CREATION);
    ExpectActionUpdateState(&mut state, Action::NONE);
    state.DidCreateAndInitializeLayerTreeFrameSink();
    state.SetCanDraw(true);

    // Get into a begin frame / commit state.
    state.SetNeedsBeginMainFrame(false, false);
    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::SEND_BEGIN_MAIN_FRAME);
    assert_eq!(state.GetBeginMainFrameState(), BeginMainFrameState::SENT);
    assert!(!state.NeedsCommit());
    assert_eq!(state.NextAction(), Action::NONE);

    // Abort the commit, true means that the BeginMainFrame was sent but there
    // was no work to do on the main thread.
    state.BeginMainFrameAborted(CommitEarlyOutReason::kFinishedNoUpdates);

    // NeedsCommit should now be false because the commit was actually handled.
    assert!(!state.NeedsCommit());

    // Since the commit was aborted, we don't need to try and draw.
    ExpectActionUpdateState(&mut state, Action::NONE);
    state.OnBeginImplFrameDeadline();
    ExpectActionUpdateState(&mut state, Action::NONE);

    // Verify another commit doesn't start on another frame either.
    assert!(!state.NeedsCommit());
    assert_eq!(state.GetBeginMainFrameState(), BeginMainFrameState::IDLE);

    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::NONE);
    state.OnBeginImplFrameDeadline();
    ExpectActionUpdateState(&mut state, Action::NONE);

    // Verify another commit can start if requested, though.
    state.SetNeedsBeginMainFrame(false, false);
    assert_eq!(state.GetBeginMainFrameState(), BeginMainFrameState::IDLE);
    state.IssueNextBeginImplFrame();
    assert_eq!(state.NextAction(), Action::SEND_BEGIN_MAIN_FRAME);
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:2329-2347
#[test]
fn TestNoBeginFrameNeededWhenInvisible() {
    let default_scheduler_settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&default_scheduler_settings);
    SetUpVisibleWithFrameSink(&mut state);

    assert!(!state.BeginFrameNeeded());
    state.SetNeedsRedrawForTest(true);
    assert!(state.BeginFrameNeeded());

    state.SetVisible(false);
    assert!(!state.BeginFrameNeeded());

    state.SetVisible(true);
    assert!(state.BeginFrameNeeded());
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:2349-2368
#[test]
fn TestNoBeginMainFrameWhenInvisible() {
    let default_scheduler_settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&default_scheduler_settings);
    SetUpVisibleWithFrameSink(&mut state);
    state.SetVisible(false);
    state.SetNeedsBeginMainFrame(false, false);
    assert_eq!(state.NextAction(), Action::NONE);
    assert!(!state.BeginFrameNeeded());

    // When become visible again, the needs commit should still be pending.
    state.SetVisible(true);
    assert!(state.BeginFrameNeeded());
    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::SEND_BEGIN_MAIN_FRAME);
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:2640-2657
#[test]
fn TestTriggerDeadlineImmediatelyWhenInvisible() {
    let default_scheduler_settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&default_scheduler_settings);
    SetUpState(&mut state);

    state.SetNeedsBeginMainFrame(false, false);

    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::SEND_BEGIN_MAIN_FRAME);
    ExpectActionUpdateState(&mut state, Action::NONE);
    assert!(!state.ShouldTriggerBeginImplFrameDeadlineImmediately());

    state.SetVisible(false);
    ExpectActionUpdateState(&mut state, Action::NONE);
    assert!(state.ShouldAbortCurrentFrame());
    assert!(state.ShouldTriggerBeginImplFrameDeadlineImmediately());
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:2679-2700
#[test]
fn TestDeferBeginMainFrame() {
    let settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&settings);
    SetUpState(&mut state);

    state.SetDeferBeginMainFrame(true);

    state.SetNeedsBeginMainFrame(false, false);
    assert!(!state.BeginFrameNeeded());
    ExpectActionUpdateState(&mut state, Action::NONE);

    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::NONE);

    state.OnBeginImplFrameDeadline();
    ExpectActionUpdateState(&mut state, Action::NONE);

    state.SetDeferBeginMainFrame(false);
    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::SEND_BEGIN_MAIN_FRAME);
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:2702-2713
#[test]
fn EarlyOutCommitWantsProactiveBeginFrame() {
    let settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&settings);
    SetUpState(&mut state);

    assert!(!state.ProactiveBeginFrameWanted());
    let commit_has_no_updates = true;
    state.WillCommit(commit_has_no_updates);
    assert!(state.ProactiveBeginFrameWanted());
    state.IssueNextBeginImplFrame();
    assert!(!state.ProactiveBeginFrameWanted());
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:2749-2760
#[test]
fn NoImplSideInvalidationsWhileInvisible() {
    let settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&settings);
    SetUpState(&mut state);

    // No impl-side invalidations should be performed while we are not visible.
    state.SetVisible(false);
    let needs_first_draw_on_activation = true;
    state.SetNeedsImplSideInvalidation(needs_first_draw_on_activation);
    state.IssueNextBeginImplFrame();
    ExpectActionUpdateState(&mut state, Action::NONE);
}

// Source: cc/scheduler/scheduler_state_machine_unittest.cc:3079-3096
#[test]
fn PrepareTilesWaitForImplSideInvalidation() {
    // PrepareTiles
    let settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&settings);
    SetUpState(&mut state);

    // Request a PrepareTiles and impl-side invalidation. The impl-side
    // invalidation should run first, since it will perform PrepareTiles as
    // well.
    let needs_first_draw_on_activation = true;
    state.SetNeedsImplSideInvalidation(needs_first_draw_on_activation);
    state.SetNeedsPrepareTiles();
    state.IssueNextBeginImplFrame();
    state.OnBeginImplFrameDeadline();
    ExpectActionUpdateState(&mut state, Action::PERFORM_IMPL_SIDE_INVALIDATION);
    state.DidPrepareTiles();
    ExpectActionUpdateState(&mut state, Action::NONE);
}

// A commit can prepare the previous viewport between two impl deadlines.
// The new draw observes fresh input and publishes different priorities.
#[test]
fn PrepareTilesAfterDrawChangesPriorities() {
    let settings = SchedulerSettings::default();
    let mut state = StateMachine::new(&settings);
    SetUpState(&mut state);
    state.DidPrepareTiles();
    state.SetNeedsRedraw();
    state.IssueNextBeginImplFrame();
    state.OnBeginImplFrameDeadline();
    assert_eq!(state.NextAction(), Action::DRAW_IF_POSSIBLE);
    state.WillDraw();
    assert!(!state.ShouldPrepareTiles());
    state.SetNeedsPrepareTiles();
    state.SetNeedsPrepareTiles();
    state.DidDraw(DrawResult::kSuccess);
    ExpectActionUpdateState(&mut state, Action::PREPARE_TILES);
    state.DidPrepareTiles();
    ExpectActionUpdateState(&mut state, Action::NONE);
}
