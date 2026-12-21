//! media::AudioBuffer and media::AudioBufferQueue (media/base/
//! audio_buffer.cc, audio_buffer_queue.cc): decoded planar float frames
//! with their media timestamps, read and peeked across buffer boundaries.

use std::collections::VecDeque;

/// A decoded buffer: planar float samples and the media time of its first
/// frame, in seconds.
#[derive(Clone, Debug)]
pub struct AudioBuffer {
    pub channels: Vec<Vec<f32>>,
    pub sample_rate: u32,
    pub timestamp: f64,
}

impl AudioBuffer {
    pub fn frames(&self) -> usize {
        self.channels.first().map_or(0, Vec::len)
    }
    /// AudioBuffer::TrimStart.
    pub fn TrimStart(&mut self, frames: usize) {
        let frames = frames.min(self.frames());
        for channel in &mut self.channels {
            channel.drain(..frames);
        }
        self.timestamp += frames as f64 / self.sample_rate.max(1) as f64;
    }
}

/// AudioBufferQueue: the buffers in order and the read offset into the
/// front one.
#[derive(Default)]
pub struct AudioBufferQueue {
    buffers: VecDeque<AudioBuffer>,
    front_offset: usize,
    frames: usize,
}

impl AudioBufferQueue {
    pub fn Clear(&mut self) {
        self.buffers.clear();
        self.front_offset = 0;
        self.frames = 0;
    }
    pub fn Append(&mut self, buffer: AudioBuffer) {
        self.frames += buffer.frames();
        self.buffers.push_back(buffer);
    }
    pub fn frames(&self) -> usize {
        self.frames
    }
    /// The media time of the next frame ReadFrames returns.
    pub fn FrontTimestamp(&self) -> Option<f64> {
        let front = self.buffers.front()?;
        Some(front.timestamp + self.front_offset as f64 / front.sample_rate.max(1) as f64)
    }
    /// AudioBufferQueue::ReadFrames: copies up to `frames` frames into
    /// `dest` at `dest_offset` and consumes them.
    pub fn ReadFrames(&mut self, frames: usize, dest_offset: usize, dest: &mut [Vec<f32>]) -> usize {
        let read = self.InternalRead(frames, true, 0, dest_offset, dest);
        read
    }
    /// AudioBufferQueue::PeekFrames: copies `frames` frames starting
    /// `source_offset` frames past the front without consuming them.
    pub fn PeekFrames(&mut self, frames: usize, source_offset: usize, dest_offset: usize, dest: &mut [Vec<f32>]) -> usize {
        self.InternalRead(frames, false, source_offset, dest_offset, dest)
    }
    /// AudioBufferQueue::SeekFrames: consume `frames` frames.
    pub fn SeekFrames(&mut self, frames: usize) {
        let mut remaining = frames.min(self.frames);
        self.frames -= remaining;
        while remaining > 0 {
            let Some(front) = self.buffers.front() else {
                break;
            };
            let available = front.frames() - self.front_offset;
            if remaining < available {
                self.front_offset += remaining;
                break;
            }
            remaining -= available;
            self.buffers.pop_front();
            self.front_offset = 0;
        }
    }

    // AudioBufferQueue::InternalRead (audio_buffer_queue.cc).
    fn InternalRead(
        &mut self,
        frames: usize,
        advance: bool,
        source_offset: usize,
        dest_offset: usize,
        dest: &mut [Vec<f32>],
    ) -> usize {
        let mut taken = 0usize;
        let mut skip = source_offset;
        let mut index = 0usize;
        let mut offset_in_buffer = self.front_offset;
        while taken < frames && index < self.buffers.len() {
            let buffer = &self.buffers[index];
            let available = buffer.frames().saturating_sub(offset_in_buffer);
            if skip >= available {
                skip -= available;
                index += 1;
                offset_in_buffer = 0;
                continue;
            }
            let start = offset_in_buffer + skip;
            skip = 0;
            let count = (buffer.frames() - start).min(frames - taken);
            for (channel_index, channel) in dest.iter_mut().enumerate() {
                let Some(source) = buffer.channels.get(channel_index).or_else(|| buffer.channels.first()) else {
                    continue;
                };
                let to = dest_offset + taken;
                if to + count <= channel.len() {
                    channel[to..to + count].copy_from_slice(&source[start..start + count]);
                }
            }
            taken += count;
            if start + count >= buffer.frames() {
                index += 1;
                offset_in_buffer = 0;
            } else {
                offset_in_buffer = start + count;
            }
        }
        if advance {
            self.SeekFrames(taken);
        }
        taken
    }
}
