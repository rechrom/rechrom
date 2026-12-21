//! media::Ranges<T> (media/base/ranges.h): an ordered list of disjoint
//! [start, end) ranges, merged as they are added. The element's buffered,
//! seekable and played TimeRanges are built from it.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ranges {
    ranges: Vec<(f64, f64)>,
}

impl Ranges {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn Single(start: f64, end: f64) -> Self {
        let mut ranges = Self::new();
        ranges.Add(start, end);
        ranges
    }
    /// Ranges::Add: insert [start, end), merging every range it touches.
    pub fn Add(&mut self, start: f64, end: f64) {
        if !(start <= end) {
            return;
        }
        let mut start = start;
        let mut end = end;
        let mut merged = Vec::with_capacity(self.ranges.len() + 1);
        let mut inserted = false;
        for &(s, e) in &self.ranges {
            if e < start {
                merged.push((s, e));
            } else if s > end {
                if !inserted {
                    merged.push((start, end));
                    inserted = true;
                }
                merged.push((s, e));
            } else {
                start = start.min(s);
                end = end.max(e);
            }
        }
        if !inserted {
            merged.push((start, end));
        }
        self.ranges = merged;
    }
    pub fn size(&self) -> usize {
        self.ranges.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }
    pub fn start(&self, index: usize) -> f64 {
        self.ranges[index].0
    }
    pub fn end(&self, index: usize) -> f64 {
        self.ranges[index].1
    }
    pub fn Iter(&self) -> impl Iterator<Item = (f64, f64)> + '_ {
        self.ranges.iter().copied()
    }
    /// WebTimeRanges::Contain: whether `time` lies in a range (inclusive).
    pub fn Contain(&self, time: f64) -> bool {
        self.ranges.iter().any(|&(s, e)| s <= time && time <= e)
    }
    /// WebTimeRanges::Nearest (third_party/blink/renderer/platform/media/
    /// web_time_range.cc): `new_playback_position` if it is in a range,
    /// otherwise the closest range edge; on a tie, the edge closer to
    /// `current_playback_position`.
    pub fn Nearest(&self, new_playback_position: f64, current_playback_position: f64) -> f64 {
        let mut best_match = 0.0;
        let mut best_delta = f64::INFINITY;
        for &(start, end) in &self.ranges {
            if start <= new_playback_position && new_playback_position <= end {
                return new_playback_position;
            }
            let (candidate, delta) = if new_playback_position <= start {
                (start, start - new_playback_position)
            } else {
                (end, new_playback_position - end)
            };
            if delta < best_delta
                || (delta == best_delta
                    && (candidate - current_playback_position).abs()
                        <= (best_match - current_playback_position).abs())
            {
                best_delta = delta;
                best_match = candidate;
            }
        }
        best_match
    }
}
