//! media::VideoRendererAlgorithm (media/filters/video_renderer_algorithm.cc
//! at 6c1d401f): the queue of decoded frames ahead of the clock and the
//! choice of the frame for each render interval.
//!
//! Each Render(deadline_min, deadline_max) picks the frame that covers the
//! most of the interval (FindBestFrameByCoverage), else the frame with the
//! least drift from the interval start (FindBestFrameByDrift); frames
//! before the chosen one leave the queue, and those never rendered count as
//! dropped. Frame end times are the next frame's start, the last frame's
//! estimated from the average frame duration (UpdateFrameStatistics).
//!
//! Deviations: the deadlines are media times (the VideoRendererImpl maps
//! the sink's wall-clock interval onto the TimeSource before calling, which
//! Chromium does per frame through WallClockTimeCB); the cadence path
//! (VideoCadenceEstimator, FindBestFrameByCadence) is not translated, so a
//! frame rate that is an exact fraction of the display rate is selected by
//! coverage, which picks the same frames without the cadence's long-term
//! smoothing.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::video_renderer::VideoFrame;

/// The frame duration assumed before two frames give one (30 fps).
const DEFAULT_FRAME_DURATION: f64 = 1.0 / 30.0;
/// The frame-duration samples averaged (kMovingAverageSamples).
const MOVING_AVERAGE_SAMPLES: usize = 32;

struct ReadyFrame {
    frame: Arc<VideoFrame>,
    start: f64,
    end: f64,
    render_count: u32,
}

pub struct VideoRendererAlgorithm {
    frames: VecDeque<ReadyFrame>,
    have_rendered_frames: bool,
    durations: VecDeque<f64>,
    average_frame_duration: f64,
    frames_dropped_during_enqueue: usize,
}

impl Default for VideoRendererAlgorithm {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoRendererAlgorithm {
    pub fn new() -> Self {
        Self {
            frames: VecDeque::new(),
            have_rendered_frames: false,
            durations: VecDeque::new(),
            average_frame_duration: DEFAULT_FRAME_DURATION,
            frames_dropped_during_enqueue: 0,
        }
    }

    /// VideoRendererAlgorithm::Reset (a seek or flush): the queue empties.
    pub fn Reset(&mut self) {
        self.frames.clear();
        self.have_rendered_frames = false;
        self.durations.clear();
        self.average_frame_duration = DEFAULT_FRAME_DURATION;
        self.frames_dropped_during_enqueue = 0;
    }

    pub fn FramesQueued(&self) -> usize {
        self.frames.len()
    }

    /// EffectiveFramesQueued: the frames still to be shown at or after
    /// `media_time`.
    pub fn EffectiveFramesQueued(&self, media_time: f64) -> usize {
        self.frames.iter().filter(|frame| frame.end > media_time).count()
    }

    pub fn AverageFrameDuration(&self) -> f64 {
        self.average_frame_duration
    }

    /// The frames dropped while enqueuing since the last call
    /// (frames_dropped_during_enqueue_).
    pub fn TakeFramesDroppedDuringEnqueue(&mut self) -> usize {
        std::mem::take(&mut self.frames_dropped_during_enqueue)
    }

    /// VideoRendererAlgorithm::EnqueueFrame: insert in timestamp order. A
    /// frame older than the last rendered one is dropped; a frame with the
    /// timestamp of a queued one replaces it.
    pub fn EnqueueFrame(&mut self, frame: Arc<VideoFrame>) {
        let start = frame.timestamp;
        if self.have_rendered_frames && self.frames.front().is_some_and(|first| start < first.start) {
            self.frames_dropped_during_enqueue += 1;
            return;
        }
        let index = self.frames.partition_point(|queued| queued.start < start);
        let ready = ReadyFrame {
            frame,
            start,
            end: start + self.average_frame_duration,
            render_count: 0,
        };
        if self.frames.get(index).is_some_and(|queued| queued.start == start) {
            self.frames[index] = ready;
        } else {
            self.frames.insert(index, ready);
        }
        self.UpdateFrameStatistics(index);
    }

    // UpdateFrameStatistics: the average duration and every end time.
    fn UpdateFrameStatistics(&mut self, inserted: usize) {
        if inserted > 0 {
            let duration = self.frames[inserted].start - self.frames[inserted - 1].start;
            if duration > 0.0 {
                self.durations.push_back(duration);
            }
        }
        if inserted + 1 < self.frames.len() {
            let duration = self.frames[inserted + 1].start - self.frames[inserted].start;
            if duration > 0.0 {
                self.durations.push_back(duration);
            }
        }
        while self.durations.len() > MOVING_AVERAGE_SAMPLES {
            self.durations.pop_front();
        }
        if !self.durations.is_empty() {
            self.average_frame_duration = self.durations.iter().sum::<f64>() / self.durations.len() as f64;
        }
        let count = self.frames.len();
        for index in 0..count {
            self.frames[index].end = if index + 1 < count {
                self.frames[index + 1].start
            } else {
                self.frames[index].start + self.average_frame_duration
            };
        }
    }

    /// The frame to show before rendering starts (VideoRendererImpl's
    /// first frame after StartPlayingFrom: the last frame at or before
    /// `start`, else the first frame).
    pub fn FirstFrameFor(&self, start: f64) -> Option<Arc<VideoFrame>> {
        self.frames
            .iter()
            .rev()
            .find(|frame| frame.start <= start)
            .or_else(|| self.frames.front())
            .map(|frame| frame.frame.clone())
    }

    /// Drop the frames that end before `start`, keeping the last one that
    /// begins at or before it (VideoRendererImpl's IsBeforeStartTime check
    /// on decoded frames).
    pub fn DropFramesBefore(&mut self, start: f64) {
        while self.frames.len() > 1 && self.frames[1].start <= start {
            self.frames.pop_front();
        }
    }

    /// VideoRendererAlgorithm::Render: the frame for the interval
    /// [deadline_min, deadline_max) and the frames dropped to reach it.
    pub fn Render(&mut self, deadline_min: f64, deadline_max: f64) -> (Option<Arc<VideoFrame>>, usize) {
        if self.frames.is_empty() {
            return (None, 0);
        }
        let selected = self
            .FindBestFrameByCoverage(deadline_min, deadline_max)
            .unwrap_or_else(|| self.FindBestFrameByDrift(deadline_min));
        let mut dropped = 0;
        for _ in 0..selected {
            if let Some(frame) = self.frames.pop_front() {
                if frame.render_count == 0 && self.have_rendered_frames {
                    dropped += 1;
                }
            }
        }
        let first = self.frames.front_mut().expect("the selected frame is queued");
        first.render_count += 1;
        self.have_rendered_frames = true;
        (Some(first.frame.clone()), dropped)
    }

    // FindBestFrameByCoverage: the frame with the largest overlap of the
    // interval; ties go to the earlier frame.
    fn FindBestFrameByCoverage(&self, deadline_min: f64, deadline_max: f64) -> Option<usize> {
        let mut best = None;
        let mut best_coverage = 0.0;
        for (index, frame) in self.frames.iter().enumerate() {
            if frame.start >= deadline_max {
                break;
            }
            let coverage = frame.end.min(deadline_max) - frame.start.max(deadline_min);
            if coverage > best_coverage {
                best_coverage = coverage;
                best = Some(index);
            }
        }
        best
    }

    // FindBestFrameByDrift: the frame nearest the interval start.
    fn FindBestFrameByDrift(&self, deadline_min: f64) -> usize {
        let mut best = 0;
        let mut best_drift = f64::INFINITY;
        for (index, frame) in self.frames.iter().enumerate() {
            let drift = if frame.start <= deadline_min && deadline_min < frame.end {
                0.0
            } else {
                (frame.start - deadline_min).abs().min((frame.end - deadline_min).abs())
            };
            if drift < best_drift {
                best_drift = drift;
                best = index;
            }
        }
        best
    }

    /// RemoveExpiredFrames: drop the frames that end before `deadline`,
    /// always keeping the newest; returns how many were never rendered.
    pub fn RemoveExpiredFrames(&mut self, deadline: f64) -> usize {
        let mut dropped = 0;
        while self.frames.len() > 1 && self.frames[0].end <= deadline {
            if let Some(frame) = self.frames.pop_front() {
                if frame.render_count == 0 {
                    dropped += 1;
                }
            }
        }
        dropped
    }
}
