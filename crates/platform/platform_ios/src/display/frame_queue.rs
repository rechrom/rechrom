//! SoftwareOutputDeviceMac::BeginPaint, components/viz/service/display_embedder/
//! software_output_device_mac.cc:112-155. The CGDataProvider's reference
//! plays the role of IOSurfaceIsInUse for the UIKit software output device.
use std::{collections::VecDeque, io, sync::Arc};

const MAX_BUFFERS: usize = 4;

pub(crate) struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

#[derive(Default)]
pub(crate) struct FrameQueue {
    buffers: VecDeque<Arc<Frame>>,
}

impl FrameQueue {
    pub fn acquire(&mut self, width: u32, height: u32) -> io::Result<Box<Frame>> {
        if self
            .buffers
            .front()
            .is_some_and(|f| (f.width, f.height) != (width, height))
        {
            self.discard();
        }
        // A swap ACK can precede the release of the corresponding CGImage.
        // Only transfer ownership of pixels when the queue is the sole owner.
        if let Some(index) = self.buffers.iter().position(|f| Arc::strong_count(f) == 1) {
            if let Some(frame) = Arc::into_inner(self.buffers.remove(index).unwrap()) {
                return Ok(Box::new(frame));
            }
        }
        let len = width as usize * height as usize;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(len).map_err(io::Error::other)?;
        pixels.resize(len, 0);
        Ok(Box::new(Frame {
            width,
            height,
            pixels,
        }))
    }

    pub fn submit(&mut self, buffer: Box<Frame>) -> Arc<Frame> {
        let frame = Arc::from(buffer);
        if self.buffers.len() == MAX_BUFFERS {
            self.buffers.pop_front();
        }
        self.buffers.push_back(Arc::clone(&frame));
        frame
    }

    pub fn discard(&mut self) {
        self.buffers.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuses_only_released_pixels_even_when_images_are_released_out_of_order() {
        let mut queue = FrameQueue::default();
        let mut a = queue.acquire(2, 3).unwrap();
        a.pixels.fill(17);
        let first = queue.submit(a);
        let b = queue.acquire(2, 3).unwrap();
        let released = b.pixels.as_ptr();
        drop(queue.submit(b));
        let mut next = queue.acquire(2, 3).unwrap();
        assert_eq!(next.pixels.as_ptr(), released);
        next.pixels.fill(42);
        assert_eq!(first.pixels, [17; 6]);
    }

    #[test]
    fn eviction_resize_and_disconnect_leave_published_images_alive() {
        let mut queue = FrameQueue::default();
        let mut images = Vec::new();
        for n in 0..=MAX_BUFFERS {
            let mut frame = queue.acquire(2, 3).unwrap();
            frame.pixels.fill(n as u32 + 1);
            images.push(queue.submit(frame));
        }
        assert_eq!(queue.buffers.len(), MAX_BUFFERS);
        assert_eq!(Arc::strong_count(&images[0]), 1);
        let rotated = queue.acquire(3, 2).unwrap();
        assert!(queue.buffers.is_empty());
        assert_eq!((rotated.width, rotated.height), (3, 2));
        let active = queue.submit(rotated);
        queue.discard();
        assert_eq!(Arc::strong_count(&active), 1);
        for (n, frame) in images.iter().enumerate() {
            assert_eq!(frame.pixels, [n as u32 + 1; 6]);
        }
    }
}
