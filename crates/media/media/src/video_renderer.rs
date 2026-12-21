//! The video half of the pipeline's renderer (media::VideoRenderer,
//! media/base/video_renderer.h; Chromium's VideoRendererImpl over a
//! VideoDecoderStream and the compositor's VideoFrameCompositor).
//!
//! Not implemented yet: the pipeline opens the first audio stream only, and
//! a `<video>` element plays its audio while its box keeps showing the
//! poster or the first frame `image_decoders::video_frame_decoder` extracts.
//! The next round implements this trait (a VideoRendererImpl that decodes
//! the demuxer's video packets, keeps the frames ahead of the AudioClock's
//! media time and hands the current one to the compositor's video layer)
//! and gives [`crate::pipeline`] the instance; the demuxer already reads
//! every track, so only the stream selection and this renderer change.

use std::sync::Arc;

/// One decoded video frame (media::VideoFrame's CPU form).
#[derive(Clone, Debug)]
pub struct VideoFrame {
    /// The frame's media time, in seconds.
    pub timestamp: f64,
    pub width: u32,
    pub height: u32,
    /// RGBA pixels, `width * height * 4` bytes.
    pub pixels: Arc<[u8]>,
}

// Kept: media::VideoRenderer (media/base/video_renderer.h), impl next
// round (VideoRendererImpl); the pipeline holds none yet.
/// The video renderer the pipeline drives beside its AudioRendererImpl.
pub trait VideoRenderer: Send {
    /// VideoRenderer::Initialize: the stream's natural size.
    fn Initialize(&mut self, width: u32, height: u32);
    /// VideoRenderer::Flush (a seek).
    fn Flush(&mut self);
    /// VideoRenderer::StartPlayingFrom.
    fn StartPlayingFrom(&mut self, time: f64);
    /// A decoded frame from the decoder stream.
    fn EnqueueFrame(&mut self, frame: VideoFrame);
    /// VideoRenderer::OnTimeProgressing / OnTimeStopped, with the
    /// AudioClock's media time.
    fn OnTimeUpdate(&mut self, media_time: f64, progressing: bool);
    /// VideoRendererSink's current frame (VideoFrameCompositor::
    /// GetCurrentFrame).
    fn CurrentFrame(&self) -> Option<VideoFrame>;
}
