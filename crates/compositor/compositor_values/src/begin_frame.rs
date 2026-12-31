//! Viz-owned BeginFrame values at the compositor input boundary.
//! This is boundary data, not a translation of the Viz BeginFrameSource.

use crate::location::SourceLocation;
use scroll_animation::{TimeDelta, TimeTicks};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PossibleDeadline {
    pub vsync_id: i64,
    pub latch_delta: TimeDelta,
    pub present_delta: TimeDelta,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PossibleDeadlines {
    pub os_preferred_index: usize,
    pub deadlines: Vec<PossibleDeadline>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct BeginFrameId {
    pub source_id: u64,
    pub sequence_number: u64,
}

// Source: components/viz/common/frame_sinks/begin_frame_args.cc:50-65
impl BeginFrameId {
    pub fn IsSequenceValid(self) -> bool {
        self.sequence_number != 0
    }

    pub fn IsNextInSequenceTo(self, previous: Self) -> bool {
        self.source_id == previous.source_id && self.sequence_number > previous.sequence_number
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BeginFrameArgsType {
    #[default]
    INVALID,
    NORMAL,
    MISSED,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BeginFrameArgs {
    pub frame_time: TimeTicks,
    pub deadline: TimeTicks,
    pub interval: TimeDelta,
    pub unthrottled_interval: TimeDelta,
    pub frame_id: BeginFrameId,
    pub trace_id: i64,
    pub dispatch_time: TimeTicks,
    pub client_arrival_time: TimeTicks,
    pub type_: BeginFrameArgsType,
    pub on_critical_path: bool,
    pub animate_only: bool,
    pub frames_throttled_since_last: u64,
    pub created_from: Option<SourceLocation>,
    pub possible_deadlines: Option<PossibleDeadlines>,
}

impl Default for BeginFrameArgs {
    fn default() -> Self {
        Self {
            frame_time: TimeTicks::Min(),
            deadline: TimeTicks::Min(),
            interval: TimeDelta::Microseconds(-1),
            unthrottled_interval: TimeDelta::Microseconds(-1),
            frame_id: BeginFrameId::default(),
            trace_id: -1,
            dispatch_time: TimeTicks::default(),
            client_arrival_time: TimeTicks::default(),
            type_: BeginFrameArgsType::INVALID,
            on_critical_path: true,
            animate_only: false,
            frames_throttled_since_last: 0,
            created_from: None,
            possible_deadlines: None,
        }
    }
}

impl BeginFrameArgs {
    pub const kStartingSourceId: u64 = 0;
    pub const kManualSourceId: u64 = u32::MAX as u64;
    pub const kInvalidFrameNumber: u64 = 0;
    pub const kStartingFrameNumber: u64 = 1;

    pub fn IsValid(&self) -> bool {
        self.interval >= TimeDelta::default()
    }
    pub const fn DefaultInterval() -> TimeDelta {
        TimeDelta::Microseconds(1_000_000 / 60)
    }
    pub const fn MinInterval() -> TimeDelta {
        TimeDelta::Microseconds(0)
    }
}

// Source: components/viz/common/frame_sinks/begin_frame_args.h BeginFrameAck.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BeginFrameAck {
    pub frame_id: BeginFrameId,
    pub trace_id: i64,
    pub has_damage: bool,
}
impl Default for BeginFrameAck {
    fn default() -> Self {
        Self {
            frame_id: BeginFrameId::default(),
            trace_id: -1,
            has_damage: false,
        }
    }
}
impl BeginFrameAck {
    pub fn new(args: &BeginFrameArgs, has_damage: bool) -> Self {
        Self {
            frame_id: args.frame_id,
            trace_id: args.trace_id,
            has_damage,
        }
    }
}
