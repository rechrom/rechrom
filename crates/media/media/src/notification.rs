//! The media thread's posts to the document thread (PipelineImpl's
//! RendererWrapper posting each PipelineImpl::On* callback to the main task
//! runner, which runs it on WebMediaPlayerImpl as a main-thread task).
//!
//! One queue per ExecutionContext: every player of the Window posts here,
//! and the bindings run each notification as one task on the Window's task
//! runner. The same queue carries the data sources' wake-ups for their
//! document-thread loaders (ResourceMultiBufferDataProvider's URL loader
//! client messages arrive on the main thread).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The document thread's wake (the Page's document thread event loop).
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// media::BufferingState.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferingState {
    HaveNothing,
    HaveEnough,
}

/// media::PipelineStatus codes the element distinguishes
/// (WebMediaPlayerImpl::OnError, PipelineErrorToNetworkState).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PipelineStatus {
    /// DEMUXER_ERROR_COULD_NOT_OPEN / DEMUXER_ERROR_COULD_NOT_PARSE.
    DemuxerErrorCouldNotOpen,
    /// DEMUXER_ERROR_NO_SUPPORTED_STREAMS.
    DemuxerErrorNoSupportedStreams,
    /// DECODER_ERROR_NOT_SUPPORTED.
    DecoderErrorNotSupported,
    /// DECODER_ERROR_NOT_SUPPORTED from the video decoder stream (no
    /// decoder takes the video stream's config).
    VideoDecoderErrorNotSupported,
    /// PIPELINE_ERROR_NETWORK.
    PipelineErrorNetwork,
    /// PIPELINE_ERROR_DECODE.
    PipelineErrorDecode,
}

/// PipelineMetadata (media/base/pipeline_metadata.h) with the duration the
/// demuxer reported.
#[derive(Clone, Copy, Debug)]
pub struct PipelineMetadata {
    pub has_audio: bool,
    pub has_video: bool,
    /// Seconds; +inf when the container does not know it.
    pub duration: f64,
    pub channels: u32,
    pub sample_rate: u32,
    /// PipelineMetadata::natural_size: the video stream's size from its
    /// decoder config (None without a video stream).
    pub natural_size: Option<(u32, u32)>,
    /// A decoder was selected for the video stream, so its frames will
    /// reach the compositor (false: the video stream is disabled and only
    /// the audio plays).
    pub video_rendering: bool,
}

/// One PipelineImpl callback for the document thread.
#[derive(Clone, Copy, Debug)]
pub enum PipelineNotification {
    /// Pipeline::Client::OnMetadata.
    Metadata(PipelineMetadata),
    /// Pipeline::Client::OnBufferingStateChange.
    BufferingStateChanged(BufferingState),
    /// Pipeline::Client::OnDurationChange with the new duration.
    DurationChanged(f64),
    /// PipelineImpl::Seek's seek_cb (WebMediaPlayerImpl::OnPipelineSeeked).
    Seeked,
    /// Pipeline::Client::OnEnded.
    Ended,
    /// Pipeline::Client::OnError.
    Error(PipelineStatus),
    /// The video renderer's sink has a new current frame
    /// (VideoFrameCompositor's new-frame callback, WebMediaPlayerImpl::
    /// OnNewFramePresented and Repaint); the frame itself stays with the
    /// renderer (`VideoRendererImpl::TakeCurrentFrame`). Coalesced: at most
    /// one waits at a time.
    NewVideoFrame,
}

/// A notification addressed to one player of the Window.
#[derive(Clone, Copy, Debug)]
pub struct PlayerNotification {
    pub player: u64,
    pub notification: PipelineNotification,
}

/// The ExecutionContext's media task source, written from the media and
/// device threads.
#[derive(Default)]
pub struct MediaNotificationQueue {
    queue: Mutex<VecDeque<PlayerNotification>>,
    posted: AtomicBool,
    /// A data source asked its loader for a range, or a loader's transport
    /// has data (the URL loader client's messages).
    signaled: AtomicBool,
    wake: Mutex<Option<Wake>>,
}

impl MediaNotificationQueue {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
    /// The current document thread wake (bound once the Window exists).
    pub fn SetWake(&self, wake: Option<Wake>) {
        if let Ok(mut current) = self.wake.lock() {
            *current = wake;
        }
    }
    fn WakeDocument(&self) {
        let wake = self.wake.lock().ok().and_then(|wake| wake.clone());
        if let Some(wake) = wake {
            wake();
        }
    }
    /// PostTask onto the main task runner.
    pub fn Post(&self, player: u64, notification: PipelineNotification) {
        if let Ok(mut queue) = self.queue.lock() {
            queue.push_back(PlayerNotification { player, notification });
            self.posted.store(true, Ordering::Release);
        }
        self.WakeDocument();
    }
    /// The loaders have work (a transport's data arrived, or a data source
    /// asked for a new range).
    pub fn Signal(&self) {
        self.signaled.store(true, Ordering::Release);
        self.WakeDocument();
    }
    /// Whether a notification or a loader signal waits (read without
    /// locking by the task runner's turn).
    pub fn HasPosted(&self) -> bool {
        self.posted.load(Ordering::Acquire) || self.signaled.load(Ordering::Acquire)
    }
    /// The posted notifications, in order, each to run as its own task.
    pub fn Take(&self) -> Vec<PlayerNotification> {
        let Ok(mut queue) = self.queue.lock() else {
            return Vec::new();
        };
        self.posted.store(false, Ordering::Release);
        queue.drain(..).collect()
    }
    /// Whether the loaders were signaled since the last call.
    pub fn TakeSignal(&self) -> bool {
        self.signaled.swap(false, Ordering::AcqRel)
    }
}
