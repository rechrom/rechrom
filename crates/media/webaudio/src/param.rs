//! Blink modules/webaudio/audio_param_handler.cc: the AudioParam automation
//! timeline (AudioParamTimeline: InsertEvent, CancelScheduledValues,
//! CancelAndHoldAtTime, ValuesForFrameRange) and the per-quantum value
//! computation (AudioParamHandler::CalculateFinalValues: timeline value,
//! plus the connected audio-rate inputs summed to mono, clamped to the
//! nominal range).
//!
//! The control thread and the render thread each keep a timeline built by
//! the same operations (the control thread validates and answers `value`;
//! the render thread computes the values), standing in for Blink's one
//! timeline shared under the graph lock.

use std::sync::Arc;

/// AudioParam.automationRate (V8AutomationRate).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutomationRate {
    ARate,
    KRate,
}

impl AutomationRate {
    pub fn Parse(text: &str) -> Option<Self> {
        match text {
            "a-rate" => Some(Self::ARate),
            "k-rate" => Some(Self::KRate),
            _ => None,
        }
    }
    pub fn Name(self) -> &'static str {
        match self {
            Self::ARate => "a-rate",
            Self::KRate => "k-rate",
        }
    }
}

/// An AudioParam's fixed description (AudioParamHandler's default value,
/// nominal range and whether its rate may change).
#[derive(Clone, Copy, Debug)]
pub struct ParamDescriptor {
    pub name: &'static str,
    pub default_value: f32,
    pub min_value: f32,
    pub max_value: f32,
    pub rate: AutomationRate,
    /// AudioParamHandler::IsAutomationRateFixed: setting automationRate
    /// throws InvalidStateError.
    pub rate_fixed: bool,
}

impl ParamDescriptor {
    pub const fn new(name: &'static str, default_value: f32, min_value: f32, max_value: f32, rate: AutomationRate) -> Self {
        Self {
            name,
            default_value,
            min_value,
            max_value,
            rate,
            rate_fixed: false,
        }
    }
    pub const fn Fixed(mut self) -> Self {
        self.rate_fixed = true;
        self
    }
}

/// The largest finite float (the "most-positive-single-float" bound).
pub const MOST_POSITIVE_FLOAT: f32 = f32::MAX;

/// ParamEvent::Type.
#[derive(Clone, Debug, PartialEq)]
pub enum EventKind {
    SetValue,
    LinearRamp,
    ExponentialRamp,
    SetTarget { time_constant: f64 },
    SetValueCurve { curve: Arc<[f32]>, duration: f64 },
}

/// One automation call, as the bindings validated it.
#[derive(Clone, Debug)]
pub enum ParamCall {
    SetValueAtTime { value: f32, time: f64 },
    LinearRampToValueAtTime { value: f32, time: f64 },
    ExponentialRampToValueAtTime { value: f32, time: f64 },
    SetTargetAtTime { target: f32, time: f64, time_constant: f64 },
    SetValueCurveAtTime { curve: Arc<[f32]>, time: f64, duration: f64 },
    CancelScheduledValues { time: f64 },
    CancelAndHoldAtTime { time: f64 },
}

#[derive(Clone, Debug)]
struct ParamEvent {
    kind: EventKind,
    time: f64,
    value: f32,
    /// A ramp with no previous event starts at the call (ParamEvent's
    /// initial_value / call_time).
    initial_value: f32,
    call_time: f64,
    // Derived by `Recompute` (or frozen when the events before were
    // dropped): the value the previous automation has when this event
    // takes effect, and the (time, value) a ramp starts from.
    start_value: f32,
    ramp_start_time: f64,
    ramp_start_value: f32,
    anchored: bool,
}

/// Why an automation call was refused (the DOMException / RangeError the
/// bindings throw).
#[derive(Clone, Debug)]
pub struct TimelineError {
    pub name: &'static str,
    pub message: String,
}

/// AudioParamTimeline.
#[derive(Clone, Debug, Default)]
pub struct ParamTimeline {
    events: Vec<ParamEvent>,
}

impl ParamTimeline {
    pub fn HasEvents(&self) -> bool {
        !self.events.is_empty()
    }

    /// Apply a validated call at control time `now` (the context's
    /// currentTime when it was made); `default` is the param's intrinsic
    /// value. Insertion errors leave the timeline unchanged.
    pub fn Apply(&mut self, call: &ParamCall, now: f64, default: f32) -> Result<(), TimelineError> {
        match call {
            ParamCall::SetValueAtTime { value, time } => {
                self.Insert(EventKind::SetValue, *value, time.max(0.0), now, default)
            }
            ParamCall::LinearRampToValueAtTime { value, time } => {
                self.Insert(EventKind::LinearRamp, *value, time.max(0.0), now, default)
            }
            ParamCall::ExponentialRampToValueAtTime { value, time } => {
                self.Insert(EventKind::ExponentialRamp, *value, time.max(0.0), now, default)
            }
            ParamCall::SetTargetAtTime {
                target,
                time,
                time_constant,
            } => self.Insert(
                EventKind::SetTarget {
                    time_constant: *time_constant,
                },
                *target,
                time.max(now),
                now,
                default,
            ),
            ParamCall::SetValueCurveAtTime { curve, time, duration } => self.Insert(
                EventKind::SetValueCurve {
                    curve: curve.clone(),
                    duration: *duration,
                },
                curve.last().copied().unwrap_or(0.0),
                time.max(now),
                now,
                default,
            ),
            ParamCall::CancelScheduledValues { time } => {
                self.CancelScheduledValues(*time, default);
                Ok(())
            }
            ParamCall::CancelAndHoldAtTime { time } => {
                self.CancelAndHoldAtTime(*time, default);
                Ok(())
            }
        }
    }

    fn EndTime(event: &ParamEvent) -> f64 {
        match &event.kind {
            EventKind::SetValueCurve { duration, .. } => event.time + duration,
            _ => event.time,
        }
    }

    // AudioParamTimeline::InsertEvent: a new event may not overlap a
    // SetValueCurve's [time, time + duration) interval, nor may a curve
    // overlap an existing event; an event of the same type at the same
    // time replaces it.
    fn Insert(&mut self, kind: EventKind, value: f32, time: f64, now: f64, default: f32) -> Result<(), TimelineError> {
        let (new_start, new_end) = match &kind {
            EventKind::SetValueCurve { duration, .. } => (time, time + duration),
            _ => (time, time),
        };
        for event in &self.events {
            if let EventKind::SetValueCurve { duration, .. } = &event.kind {
                let end = event.time + duration;
                let overlaps = if matches!(kind, EventKind::SetValueCurve { .. }) {
                    new_start < end && event.time < new_end
                } else {
                    new_start >= event.time && new_start < end
                };
                if overlaps {
                    return Err(TimelineError {
                        name: "NotSupportedError",
                        message: format!(
                            "Events are overlapping: the new event at {time} overlaps a setValueCurveAtTime at {} for {duration} seconds",
                            event.time
                        ),
                    });
                }
            } else if matches!(kind, EventKind::SetValueCurve { .. }) && event.time > new_start && event.time < new_end {
                return Err(TimelineError {
                    name: "NotSupportedError",
                    message: format!(
                        "setValueCurveAtTime({time}, ...) overlaps an event at {}",
                        event.time
                    ),
                });
            }
        }
        let event = ParamEvent {
            kind,
            time,
            value,
            initial_value: self.ValueAtTime(now, default),
            call_time: now,
            start_value: default,
            ramp_start_time: now,
            ramp_start_value: default,
            anchored: false,
        };
        // Replace an event of the same type at the same time.
        if let Some(existing) = self.events.iter().position(|existing| {
            existing.time == event.time
                && std::mem::discriminant(&existing.kind) == std::mem::discriminant(&event.kind)
                && !matches!(existing.kind, EventKind::SetValueCurve { .. })
        }) {
            self.events[existing] = event;
        } else {
            let index = self.events.partition_point(|existing| existing.time <= event.time);
            self.events.insert(index, event);
        }
        self.Recompute(default);
        Ok(())
    }

    /// AudioParamTimeline::CancelScheduledValues: drop every event at or
    /// after `time` (and a curve still running at `time`).
    pub fn CancelScheduledValues(&mut self, time: f64, default: f32) {
        self.events.retain(|event| {
            event.time < time && !(matches!(event.kind, EventKind::SetValueCurve { .. }) && Self::EndTime(event) > time)
        });
        self.Recompute(default);
    }

    /// AudioParamTimeline::CancelAndHoldAtTime: cancel the events after
    /// `time` and hold the value the automation has at `time`.
    pub fn CancelAndHoldAtTime(&mut self, time: f64, default: f32) {
        let held = self.ValueAtTime(time, default);
        let next = self.events.partition_point(|event| event.time <= time);
        // A ramp in progress at `time` becomes a ramp of the same type that
        // ends at `time` with the held value.
        if let Some(event) = self.events.get(next) {
            if matches!(event.kind, EventKind::LinearRamp | EventKind::ExponentialRamp) {
                let mut truncated = event.clone();
                truncated.time = time;
                truncated.value = held;
                self.events.truncate(next);
                self.events.push(truncated);
                self.Recompute(default);
                return;
            }
        }
        self.events.truncate(next);
        let needs_hold = match self.events.last() {
            None => false,
            Some(last) => match &last.kind {
                EventKind::SetTarget { .. } => true,
                EventKind::SetValueCurve { .. } => Self::EndTime(last) > time,
                _ => false,
            },
        };
        // A setTarget or a curve still running at `time` is followed by a
        // setValue of the held value (a curve keeps its own rate up to
        // `time`).
        if needs_hold {
            self.events.push(ParamEvent {
                kind: EventKind::SetValue,
                time,
                value: held,
                initial_value: held,
                call_time: time,
                start_value: held,
                ramp_start_time: time,
                ramp_start_value: held,
                anchored: false,
            });
        }
        self.Recompute(default);
    }

    /// The (time, value) an event leaves behind for a following ramp.
    fn EndPoint(event: &ParamEvent) -> (f64, f32) {
        match &event.kind {
            EventKind::SetTarget { .. } => (event.time, event.start_value),
            EventKind::SetValueCurve { curve, duration } => {
                (event.time + duration, curve.last().copied().unwrap_or(event.value))
            }
            _ => (event.time, event.value),
        }
    }

    fn Recompute(&mut self, default: f32) {
        for index in 0..self.events.len() {
            if self.events[index].anchored {
                continue;
            }
            let previous = if index == 0 { None } else { Some(self.events[index - 1].clone()) };
            let event = &mut self.events[index];
            match previous {
                Some(previous) => {
                    event.start_value = SegmentValueAt(&previous, event.time);
                    let (time, value) = Self::EndPoint(&previous);
                    event.ramp_start_time = time;
                    event.ramp_start_value = value;
                }
                None => {
                    event.start_value = default;
                    event.ramp_start_time = event.call_time.min(event.time);
                    event.ramp_start_value = event.initial_value;
                }
            }
        }
    }

    /// The automation value at `time` (AudioParamTimeline::ValueForContextTime).
    pub fn ValueAtTime(&self, time: f64, default: f32) -> f32 {
        let next = self.events.partition_point(|event| event.time <= time);
        if let Some(event) = self.events.get(next) {
            match event.kind {
                EventKind::LinearRamp => return LinearRampValue(event, time),
                EventKind::ExponentialRamp => return ExponentialRampValue(event, time),
                _ => {}
            }
        }
        if next == 0 {
            return default;
        }
        SegmentValueAt(&self.events[next - 1], time)
    }

    /// AudioParamTimeline::ValuesForFrameRange: `values[i]` is the value at
    /// frame `start_frame + i`.
    pub fn ComputeValues(&self, start_frame: u64, sample_rate: f64, values: &mut [f32], default: f32) {
        if self.events.is_empty() {
            values.iter_mut().for_each(|value| *value = default);
            return;
        }
        let mut next = 0usize;
        for (offset, value) in values.iter_mut().enumerate() {
            let time = (start_frame + offset as u64) as f64 / sample_rate;
            while next < self.events.len() && self.events[next].time <= time {
                next += 1;
            }
            *value = match self.events.get(next) {
                Some(event) if event.kind == EventKind::LinearRamp => LinearRampValue(event, time),
                Some(event) if event.kind == EventKind::ExponentialRamp => ExponentialRampValue(event, time),
                _ if next == 0 => default,
                _ => SegmentValueAt(&self.events[next - 1], time),
            };
        }
    }

    /// AudioParamTimeline::RemoveOldEvents: events entirely in the past are
    /// dropped; the earliest kept event freezes what it derived from them.
    pub fn RemoveOldEvents(&mut self, now: f64) {
        let next = self.events.partition_point(|event| event.time <= now);
        if next < 2 {
            return;
        }
        let keep_from = next - 1;
        self.events.drain(..keep_from);
        self.events[0].anchored = true;
    }
}

fn LinearRampValue(event: &ParamEvent, time: f64) -> f32 {
    let (t0, v0) = (event.ramp_start_time, event.ramp_start_value);
    let (t1, v1) = (event.time, event.value);
    if time <= t0 || t1 <= t0 {
        return if time >= t1 { v1 } else { v0 };
    }
    let fraction = (time - t0) / (t1 - t0);
    (v0 as f64 + (v1 as f64 - v0 as f64) * fraction) as f32
}

fn ExponentialRampValue(event: &ParamEvent, time: f64) -> f32 {
    let (t0, v0) = (event.ramp_start_time, event.ramp_start_value);
    let (t1, v1) = (event.time, event.value);
    // Opposite signs or a zero start hold the start value until the end.
    if v0 == 0.0 || (v0 > 0.0) != (v1 > 0.0) {
        return if time >= t1 { v1 } else { v0 };
    }
    if time <= t0 || t1 <= t0 {
        return if time >= t1 { v1 } else { v0 };
    }
    let fraction = (time - t0) / (t1 - t0);
    (v0 as f64 * (v1 as f64 / v0 as f64).powf(fraction)) as f32
}

/// The value the automation of `event` has at `time` >= its time (for a
/// ramp: its end value).
fn SegmentValueAt(event: &ParamEvent, time: f64) -> f32 {
    match &event.kind {
        EventKind::SetValue | EventKind::LinearRamp | EventKind::ExponentialRamp => event.value,
        EventKind::SetTarget { time_constant } => {
            if *time_constant <= 0.0 || time < event.time {
                return if time < event.time { event.start_value } else { event.value };
            }
            let v0 = event.start_value as f64;
            let target = event.value as f64;
            (target + (v0 - target) * (-(time - event.time) / time_constant).exp()) as f32
        }
        EventKind::SetValueCurve { curve, duration } => CurveValue(curve, event.time, *duration, time),
    }
}

/// setValueCurveAtTime's interpolation: linear between the curve points
/// spread evenly over [start, start + duration).
fn CurveValue(curve: &[f32], start: f64, duration: f64, time: f64) -> f32 {
    let length = curve.len();
    if length == 0 {
        return 0.0;
    }
    if time >= start + duration || duration <= 0.0 {
        return curve[length - 1];
    }
    if time <= start {
        return curve[0];
    }
    let position = (length - 1) as f64 * (time - start) / duration;
    let k = position.floor() as usize;
    if k + 1 >= length {
        return curve[length - 1];
    }
    let fraction = (position - k as f64) as f32;
    curve[k] + (curve[k + 1] - curve[k]) * fraction
}
