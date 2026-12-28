//! HTMLMediaElement's media algorithms (third_party/blink/renderer/core/
//! html/media/html_media_element.cc at 6c1d401f, with core/html/media/
//! autoplay_policy.cc) over the `media` engine's WebMediaPlayerImpl.
//!
//! The element's state lives on the DOM's `HTMLMediaElementState` (network
//! and ready states, paused, seeking, muted, volume, rates, error, current
//! source, positions); this module keeps what Blink's element holds beside
//! it: the WebMediaPlayer, its resource loader (`media_resource_loader`),
//! the timers (load, progress, playback progress, removed-from-document,
//! deferred load), the play promise lists and the played ranges.
//!
//! The Window owns one [`WindowMediaElements`]. Its doors are:
//!
//! - the `__media` native (`Invoke`), which the Window bootstrap's
//!   `media_element.js` calls for each HTMLMediaElement member (the
//!   playback members, MediaError, TimeRanges and the play() promise);
//! - the DOM's media lifecycle facts (ParseAttribute(src), InsertedInto,
//!   RemovedFrom, SourceWasAdded / SourceWasRemoved), drained before every
//!   native call and from the media task source;
//! - the media task source: the players' pipeline notifications and the
//!   loaders' network wakes posted from other threads, run as Window tasks
//!   (`TakeCrossThreadTasks`).
//!
//! Events are scheduled as media element tasks (async_event_queue_ on
//! kMediaElementEvent), fired through the Window's EventDispatcher at the
//! element (`MediaElementHost::dispatch_event`), and cancelled with the
//! element's pending events (CancelPendingEventsAndCallbacks). The play()
//! promises are the bootstrap's; their resolution is scheduled here and
//! settled through the bootstrap's dispatcher.
//!
//! A video element's player also renders the video stream: its natural
//! size and first frame reach the element's LayoutVideo through the
//! player layout facts on the DOM state (`MediaPlayerLayout`), the resize
//! event follows each natural size change, readyState reaches
//! HAVE_ENOUGH_DATA only once a frame is available, and each new frame
//! goes to the Page's VideoFrameSubmitter through
//! `MediaElementHost::present_video_frame` (HTMLMediaElement::Repaint).
//! requestVideoFrameCallback is VideoFrameCallbackRequesterImpl
//! (modules/video_rvfc): a presented frame the element asked for queues the
//! element's execution on the Window's ScriptedAnimationController
//! (`MediaElementHost::schedule_video_frame_callbacks`), and the rendering
//! steps run `WindowMediaElements::ExecuteVideoFrameCallbacks` before the
//! requestAnimationFrame callbacks. Deviation: the metadata has no
//! processingDuration (the decoders record no processing time).
//!
//! Deviations: the autoplay policy is DocumentUserActivationRequired with
//! muted video autoplay allowed at once (Blink waits for the element to
//! become visible through an IntersectionObserver); the load event is not
//! delayed (SetShouldDelayLoadEvent); media fragments (#t=), text tracks,
//! audio/video track lists, MediaSource / MediaStream srcObject, lazy
//! loading, media controls and the security-origin / CSP checks of
//! IsSafeToLoadURL are not translated; the official playback position's
//! microtask is a task.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::io;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dom::attribute_lifecycle::MediaLifecycleChange;
use dom::media_element::{MediaDeferredLoadState, MediaErrorCode, MediaLoadState, MediaNetworkState, MediaReadyState};
use dom::persistent_document::HTMLMediaElementState;
use javascript::javascript_runtime::{HostResult, HostValue, JavaScriptFunction, JavaScriptNull, JavaScriptRealm, JavaScriptRuntime};
use loader::fetch::xhr_transport::{XMLHttpRequestData, XMLHttpRequestOperation, XMLHttpStreamOperation};
use media::mime_util;
use media::{
    ClientCall, MediaNotificationQueue, NetworkState, PipelineNotification, Preload, Ranges, ReadyState, Wake,
    WebAudioSourceProviderImpl, WebMediaPlayer, WebMediaPlayerParams,
};

use crate::media_resource_loader::MediaResourceLoader;

/// The Window bootstrap's installer of the HTMLMediaElement members:
/// `(global, native) => void`.
pub const BOOTSTRAP_SOURCE: &str = include_str!("media_element.js");

/// The realm global's native the bootstrap captures and removes.
pub const MEDIA_NATIVE: &str = "__media";

/// A task on the Window's media element event task source.
pub type MediaTask = Box<dyn FnOnce(&mut dyn JavaScriptRuntime, &JavaScriptRealm)>;

/// The frame's user activation (LocalFrame::HasStickyUserActivation /
/// HasTransientUserActivation).
#[derive(Clone, Copy, Debug, Default)]
pub struct UserActivation {
    pub has_been_active: bool,
    pub is_active: bool,
}

/// The Window's services the media elements use, bound by the facade.
pub struct MediaElementHost {
    /// The Window's current Document.
    pub document: Rc<dyn Fn() -> Option<Rc<RefCell<dom::DOM>>>>,
    /// PostTask on the media element event task source.
    pub post: Rc<dyn Fn(MediaTask)>,
    /// A one-shot timer task (TaskRunnerTimer), cancellable by its id.
    pub post_delayed: Rc<dyn Fn(Duration, Box<dyn FnOnce()>) -> u64>,
    pub cancel_delayed: Rc<dyn Fn(u64)>,
    /// Node::DispatchEvent of a trusted, cancelable, non-bubbling Event
    /// named `name` at node `node` (Event::CreateCancelable).
    pub dispatch_event: Rc<dyn Fn(u64, &'static str, &mut dyn JavaScriptRuntime, &JavaScriptRealm)>,
    /// A streamed load through the frame's URL loader.
    pub start_stream: Rc<dyn Fn(&XMLHttpRequestData) -> io::Result<Box<dyn XMLHttpStreamOperation>>>,
    /// A whole-response load through the frame's URL loader.
    pub start_request: Rc<dyn Fn(&XMLHttpRequestData) -> io::Result<Box<dyn XMLHttpRequestOperation>>>,
    pub user_activation: Rc<dyn Fn() -> UserActivation>,
    /// The Page's document thread wake, read when the media and network
    /// threads may next post (it is bound after the Window exists).
    pub document_wake: Rc<dyn Fn() -> Option<Wake>>,
    /// Platform::CreateAudioDevice's service.
    pub devices: Option<Arc<dyn media::AudioDeviceFactory>>,
    /// LocalFrameClient::CreateWebMediaPlayer and the matching MIME checks.
    pub playback: media::MediaPlayerFactory,
    /// The Page's door for presented video frames and video layout changes.
    pub present_video_frame: crate::doors::PresentVideoFrame,
    /// ScriptedAnimationController::ScheduleVideoFrameCallbacksExecution:
    /// marks the Window's video frame callback queue and requests the
    /// frame whose rendering steps run `ExecuteVideoFrameCallbacks`.
    pub schedule_video_frame_callbacks: Rc<dyn Fn()>,
}

/// The player's layout facts the element's LayoutVideo reads
/// (HTMLVideoElement's WebMediaPlayer: NaturalSize, HasAvailableVideoFrame,
/// the cc layer), kept by the element on the document thread.
#[derive(Default)]
struct MediaPlayerLayout {
    natural_size: Cell<(u32, u32)>,
    has_available_video_frame: Cell<bool>,
    has_compositor_layer: Cell<bool>,
    would_taint_origin: Cell<bool>,
}

impl dom::persistent_document::DOMMediaPlayerLayoutSource for MediaPlayerLayout {
    fn LayoutFacts(&self) -> dom::persistent_document::DOMMediaPlayerLayoutFacts {
        let (width, height) = self.natural_size.get();
        dom::persistent_document::DOMMediaPlayerLayoutFacts {
            natural_size: gfx::Size::new(width as i32, height as i32),
            has_available_video_frame: self.has_available_video_frame.get(),
            has_compositor_layer: self.has_compositor_layer.get(),
            would_taint_origin: self.would_taint_origin.get(),
        }
    }
}

/// A play() promise settlement for the bootstrap.
#[derive(Clone, Debug)]
enum Settlement {
    Resolve(u64),
    Reject(u64, &'static str, String),
}

/// HTMLMediaElement::PlayPromiseError.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlayPromiseError {
    NotSupported,
    PausedPauseCalled,
    PausedEndOfPlayback,
    PausedRemovedFromDocument,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PauseReason {
    PauseCalled,
    EndOfPlayback,
    RemovedFromDocument,
}

#[derive(Clone, Copy, Debug)]
enum TimerKind {
    Load,
    Progress,
    PlaybackProgress,
    RemovedFromDocument,
    DeferredLoad,
}

/// What a step of the algorithms reaches besides its own element.
struct Cx<'a> {
    owner: &'a WindowMediaElements,
}

impl Cx<'_> {
    fn host(&self) -> &MediaElementHost {
        &self.owner.host
    }
    fn Weak(&self) -> Weak<WindowMediaElements> {
        self.owner.weak.borrow().clone()
    }
    fn Document(&self) -> Option<Rc<RefCell<dom::DOM>>> {
        (self.owner.host.document)()
    }
    /// A mutable step on the element's DOM node.
    fn WithDoc<R>(&self, node: u64, f: impl FnOnce(&mut dom::Document, usize) -> R) -> Option<R> {
        let document = self.Document()?;
        let mut owner = document.try_borrow_mut().ok()?;
        let document = owner.GetDocumentMut();
        let index = document.FindNodeById(node)?;
        Some(f(document, index))
    }
    /// A read of the element's DOM node.
    fn ReadDoc<R>(&self, node: u64, f: impl FnOnce(&dom::Document, usize) -> R) -> Option<R> {
        let document = self.Document()?;
        let owner = document.try_borrow().ok()?;
        let document = owner.GetDocument();
        let index = document.FindNodeById(node)?;
        Some(f(document, index))
    }
    fn Settle(&self, settlement: Settlement) {
        self.owner.settlements.borrow_mut().push(settlement);
    }
    fn StartTimer(&self, node: u64, kind: TimerKind, delay: Duration) -> u64 {
        let weak = self.Weak();
        (self.host().post_delayed)(
            delay,
            Box::new(move || {
                if let Some(owner) = weak.upgrade() {
                    owner.TimerFired(node, kind);
                }
            }),
        )
    }
    fn CancelTimer(&self, timer: &mut Option<u64>) {
        if let Some(id) = timer.take() {
            (self.host().cancel_delayed)(id);
        }
    }
}

/// One media element's player, loader, timers and promise lists.
struct MediaElement {
    node: u64,
    state: Rc<HTMLMediaElementState>,
    is_video: bool,
    player: Option<Box<dyn WebMediaPlayer>>,
    player_id: u64,
    loader: Option<MediaResourceLoader>,
    provider: OnceCell<Arc<WebAudioSourceProviderImpl>>,
    pending_load_action: bool,
    load_timer: Option<u64>,
    progress_timer: Option<u64>,
    playback_progress_timer: Option<u64>,
    removed_timer: Option<u64>,
    deferred_load_timer: Option<u64>,
    previous_progress_time: Instant,
    playing: bool,
    preserves_pitch: bool,
    event_generation: u64,
    play_promise_resolvers: Vec<u64>,
    play_promise_resolve_list: Vec<u64>,
    play_promise_reject_list: Vec<u64>,
    resolve_task_active: bool,
    reject_task_active: bool,
    play_promise_error: PlayPromiseError,
    played: Ranges,
    /// MediaError's identity for the bindings' [SameObject]-like cache.
    error_serial: u64,
    /// A video element's player layout facts (installed on the DOM state's
    /// `player_layout` while a player exists).
    layout: Option<Rc<MediaPlayerLayout>>,
    /// The DOM recorded a layout change the Page has not been told of.
    layout_changed: bool,
    // VideoFrameCallbackRequesterImpl (modules/video_rvfc) and its
    // VideoFrameRequestCallbackCollection: frame_callbacks_ in id order,
    // callbacks_to_invoke_ while they run (a cancelled entry keeps its slot
    // without a callback) and next_callback_id_.
    video_frame_callbacks: Vec<(u64, Option<JavaScriptFunction>)>,
    video_frame_callbacks_to_invoke: Vec<(u64, Option<JavaScriptFunction>)>,
    next_video_frame_callback_id: u64,
    /// WebMediaPlayer::RequestVideoFrameCallback: the next presented frame
    /// calls OnRequestVideoFrameCallback.
    video_frame_callback_requested: bool,
    /// pending_execution_: an execution is queued for the rendering steps.
    video_frame_callback_pending_execution: bool,
    last_presented_frames: u64,
    consecutive_stale_frames: u32,
}

/// VideoFrameCallbackRequesterImpl's IsFrameRateRelativelyHigh
/// (video_frame_callback_requester_impl.cc:28-36): the video's frame rate is
/// within 5% of the rendering rate.
fn IsFrameRateRelativelyHigh(rendering_interval: f64, average_frame_duration: f64) -> bool {
    if average_frame_duration == 0.0 {
        return false;
    }
    const THRESHOLD: f64 = 0.05;
    THRESHOLD > (1.0 - rendering_interval / average_frame_duration).abs()
}

/// VideoFrameCallbackRequesterImpl::ExecuteVideoFrameCallbacks
/// (video_frame_callback_requester_impl.cc:207-266): the
/// VideoFrameCallbackMetadata dictionary. Its times are DOMHighResTimeStamps
/// of the Window's clock: `high_res_now_ms` is the rendering steps'
/// `frame_time`, and each presentation time keeps its offset from it
/// (DocumentLoadTiming::MonotonicTimeToZeroBasedDocumentTime), clamped to
/// Performance::ClampTimeResolution's 100 us grid.
fn VideoFrameCallbackMetadata(
    metadata: &media::VideoFramePresentationMetadata,
    high_res_now_ms: f64,
    frame_time: Instant,
) -> HostValue {
    let to_dom_time = |time: Instant| -> f64 {
        let offset_ms = if time >= frame_time {
            time.duration_since(frame_time).as_secs_f64() * 1000.0
        } else {
            -(frame_time.duration_since(time).as_secs_f64() * 1000.0)
        };
        ((high_res_now_ms + offset_ms) * 10.0).floor() / 10.0
    };
    HostValue::Record(vec![
        ("presentationTime".to_owned(), HostValue::Number(to_dom_time(metadata.presentation_time))),
        ("expectedDisplayTime".to_owned(), HostValue::Number(to_dom_time(metadata.expected_display_time))),
        ("width".to_owned(), HostValue::Number(metadata.width as f64)),
        ("height".to_owned(), HostValue::Number(metadata.height as f64)),
        ("mediaTime".to_owned(), HostValue::Number(metadata.media_time)),
        ("presentedFrames".to_owned(), HostValue::Number(metadata.presented_frames as f64)),
    ])
}

const MAX_TIMEUPDATE_EVENT_FREQUENCY: Duration = Duration::from_millis(250);
const PROGRESS_EVENT_INTERVAL: Duration = Duration::from_millis(350);
const STALLED_NOTIFICATION_INTERVAL: Duration = Duration::from_secs(3);
// html_media_element.h kMinPlaybackRate / kMaxPlaybackRate.
const MIN_PLAYBACK_RATE: f64 = 0.0625;
const MAX_PLAYBACK_RATE: f64 = 16.0;

fn ToWebReadyState(state: ReadyState) -> MediaReadyState {
    match state {
        ReadyState::HaveNothing => MediaReadyState::HaveNothing,
        ReadyState::HaveMetadata => MediaReadyState::HaveMetadata,
        ReadyState::HaveCurrentData => MediaReadyState::HaveCurrentData,
        ReadyState::HaveFutureData => MediaReadyState::HaveFutureData,
        ReadyState::HaveEnoughData => MediaReadyState::HaveEnoughData,
    }
}

fn IsValidPlaybackRate(rate: f64) -> bool {
    rate == 0.0 || (MIN_PLAYBACK_RATE..=MAX_PLAYBACK_RATE).contains(&rate)
}

fn BuildElementErrorMessage(error: &str) -> String {
    format!("MEDIA_ELEMENT_ERROR: {error}")
}

impl MediaElement {
    fn new(node: u64, state: Rc<HTMLMediaElementState>, is_video: bool) -> Self {
        Self {
            node,
            state,
            is_video,
            player: None,
            player_id: 0,
            loader: None,
            provider: OnceCell::new(),
            pending_load_action: false,
            load_timer: None,
            progress_timer: None,
            playback_progress_timer: None,
            removed_timer: None,
            deferred_load_timer: None,
            previous_progress_time: Instant::now(),
            playing: false,
            preserves_pitch: true,
            event_generation: 0,
            play_promise_resolvers: Vec::new(),
            play_promise_resolve_list: Vec::new(),
            play_promise_reject_list: Vec::new(),
            resolve_task_active: false,
            reject_task_active: false,
            play_promise_error: PlayPromiseError::NotSupported,
            played: Ranges::new(),
            error_serial: 0,
            layout: None,
            layout_changed: false,
            video_frame_callbacks: Vec::new(),
            video_frame_callbacks_to_invoke: Vec::new(),
            next_video_frame_callback_id: 0,
            video_frame_callback_requested: false,
            video_frame_callback_pending_execution: false,
            last_presented_frames: 0,
            consecutive_stale_frames: 0,
        }
    }

    // ---- requestVideoFrameCallback (VideoFrameCallbackRequesterImpl,
    // modules/video_rvfc/video_frame_callback_requester_impl.cc) ----

    // requestVideoFrameCallback (:330-342): the player calls back on its
    // next presented frame; VideoFrameRequestCallbackCollection::
    // RegisterFrameCallback numbers the callback.
    fn requestVideoFrameCallback(&mut self, callback: JavaScriptFunction) -> u64 {
        if self.player.is_some() {
            self.video_frame_callback_requested = true;
        }
        self.next_video_frame_callback_id += 1;
        let id = self.next_video_frame_callback_id;
        self.video_frame_callbacks.push((id, Some(callback)));
        id
    }

    // cancelVideoFrameCallback (:351-353) ->
    // VideoFrameRequestCallbackCollection::CancelFrameCallback: a pending
    // callback is erased, one of the running frame only marked cancelled.
    fn cancelVideoFrameCallback(&mut self, id: u64) {
        if let Some(index) = self.video_frame_callbacks.iter().position(|(entry, _)| *entry == id) {
            self.video_frame_callbacks.remove(index);
            return;
        }
        if let Some(entry) = self.video_frame_callbacks_to_invoke.iter_mut().find(|(entry, _)| *entry == id) {
            entry.1 = None;
        }
    }

    // OnRequestVideoFrameCallback (:194-205).
    fn OnRequestVideoFrameCallback(&mut self, cx: &Cx) {
        if self.video_frame_callbacks.is_empty() {
            return;
        }
        self.ScheduleVideoFrameCallbackExecution(cx);
    }

    // ScheduleExecution (:108-121) -> ScheduleWindowRaf (:98-106): the
    // element's OnExecution joins the ScriptedAnimationController's video
    // frame callback queue for the next rendering steps.
    fn ScheduleVideoFrameCallbackExecution(&mut self, cx: &Cx) {
        if self.video_frame_callback_pending_execution {
            return;
        }
        self.video_frame_callback_pending_execution = true;
        cx.owner.video_frame_callback_queue.borrow_mut().push(self.node);
        (cx.host().schedule_video_frame_callbacks)();
    }

    // OnWebMediaPlayerCleared (:77-93): the queued executions are dropped
    // (the weak factory's invalidation) and the presented-frame count
    // restarts with the next player.
    fn OnWebMediaPlayerCleared(&mut self, cx: &Cx) {
        let node = self.node;
        cx.owner.video_frame_callback_queue.borrow_mut().retain(|queued| *queued != node);
        self.video_frame_callback_requested = false;
        self.video_frame_callback_pending_execution = false;
        self.last_presented_frames = 0;
        self.consecutive_stale_frames = 0;
    }

    // OnExecution (:268-306), up to the callbacks: None when nothing runs
    // and nothing reschedules (no callbacks, no player, no frame yet);
    // otherwise the metadata to run the callbacks with
    // (ExecuteVideoFrameCallbacks, :207-266, which moves them into
    // callbacks_to_invoke_; None for a stale frame) and whether the video's
    // frame rate is close to the rendering rate, for
    // FinishVideoFrameCallbacks.
    fn OnExecution(&mut self, high_res_now_ms: f64, frame_time: Instant) -> Option<(Option<HostValue>, bool)> {
        self.video_frame_callback_pending_execution = false;
        if self.video_frame_callbacks.is_empty() {
            return None;
        }
        let metadata = self.player.as_ref()?.GetVideoFramePresentationMetadata()?;
        let is_hfr = IsFrameRateRelativelyHigh(metadata.rendering_interval, metadata.average_frame_duration);
        if self.last_presented_frames == metadata.presented_frames {
            self.consecutive_stale_frames += 1;
            return Some((None, is_hfr));
        }
        self.consecutive_stale_frames = 0;
        self.last_presented_frames = metadata.presented_frames;
        let value = VideoFrameCallbackMetadata(&metadata, high_res_now_ms, frame_time);
        // VideoFrameRequestCallbackCollection::ExecuteFrameCallbacks:
        // callbacks registered from now on wait for the next frame.
        self.video_frame_callbacks_to_invoke.clear();
        std::mem::swap(&mut self.video_frame_callbacks_to_invoke, &mut self.video_frame_callbacks);
        Some((Some(value), is_hfr))
    }

    // The callback at `index` of the running execution (None past the end,
    // Some(None) for a cancelled one), taken out of its slot.
    fn TakeVideoFrameCallbackToInvoke(&mut self, index: usize) -> Option<Option<JavaScriptFunction>> {
        self.video_frame_callbacks_to_invoke
            .get_mut(index)
            .map(|(_, callback)| callback.take())
    }

    // The end of OnExecution (:288-306): callbacks_to_invoke_ empties, and a
    // video whose frame rate is close to the rendering rate schedules its
    // next execution at once (unless paused or stale twice), so thread
    // hops never make OnRequestVideoFrameCallback miss the rendering steps.
    fn FinishVideoFrameCallbacks(&mut self, cx: &Cx, is_hfr: bool) {
        self.video_frame_callbacks_to_invoke.clear();
        if is_hfr && !self.video_frame_callbacks.is_empty() && self.consecutive_stale_frames < 2 {
            self.ScheduleVideoFrameCallbackExecution(cx);
        }
    }

    // ---- the video layer and layout facts ----

    // HTMLVideoElement::UpdateLayoutObject: the DOM records the element's
    // layout change; the Page hears of it with the next presentation.
    fn LayoutFactsChanged(&mut self, cx: &Cx) {
        if !self.is_video {
            return;
        }
        if cx
            .WithDoc(self.node, |document, index| document.MediaPlayerLayoutFactsChanged(index))
            .unwrap_or(false)
        {
            self.layout_changed = true;
        }
    }

    // The frame and layout changes for the Page (HTMLMediaElement::Repaint,
    // and the layout update the facts' change needs).
    fn PresentToPage(&mut self, cx: &Cx, frame: Option<media::VideoFrameResource>) {
        let layout_changed = std::mem::take(&mut self.layout_changed);
        if frame.is_none() && !layout_changed {
            return;
        }
        if frame.is_some() {
            if let Some(layout) = &self.layout {
                layout.has_compositor_layer.set(true);
            }
        }
        (cx.host().present_video_frame)(crate::doors::VideoFramePresentation {
            node: self.node,
            frame,
            layout_changed,
        });
    }

    // The player's natural size into the layout facts
    // (WebMediaPlayer::NaturalSize).
    fn UpdateNaturalSize(&mut self, cx: &Cx) {
        let Some(size) = self.player.as_ref().map(|player| player.NaturalSize()) else {
            return;
        };
        let Some(layout) = self.layout.clone() else {
            return;
        };
        if layout.natural_size.replace(size) != size {
            self.LayoutFactsChanged(cx);
        }
    }

    // A new player's layout facts on the element's DOM state (the
    // HTMLVideoElement reaching its WebMediaPlayer).
    fn InstallPlayerLayout(&mut self) {
        if !self.is_video {
            return;
        }
        let layout = Rc::new(MediaPlayerLayout::default());
        *self.state.player_layout.borrow_mut() =
            Some(layout.clone() as Rc<dyn dom::persistent_document::DOMMediaPlayerLayoutSource>);
        self.layout = Some(layout);
    }

    // The player is gone: its facts leave the element (the LayoutVideo
    // falls back to the poster or no natural size).
    fn ClearPlayerLayout(&mut self, cx: &Cx) {
        if self.layout.take().is_none() {
            return;
        }
        *self.state.player_layout.borrow_mut() = None;
        *self.state.current_video_frame.borrow_mut() = None;
        self.state.video_would_taint_origin.set(false);
        self.LayoutFactsChanged(cx);
        self.PresentToPage(cx, None);
    }

    /// HTMLVideoElement::getVideoPlaybackQuality's counts:
    /// [totalVideoFrames, droppedVideoFrames].
    fn VideoPlaybackQuality(&self) -> HostValue {
        let statistics = self
            .player
            .as_ref()
            .map(|player| player.VideoPlaybackStatistics())
            .unwrap_or_default();
        HostValue::Array(vec![
            HostValue::Number(statistics.frames_decoded as f64),
            HostValue::Number(statistics.frames_dropped as f64),
        ])
    }

    // ---- DOM-owned state ----

    fn NetworkState(&self) -> MediaNetworkState {
        self.state.network.get()
    }
    fn ReadyState(&self) -> MediaReadyState {
        self.state.ready.get()
    }
    fn Paused(&self) -> bool {
        self.state.paused.get()
    }
    fn Seeking(&self) -> bool {
        self.state.seeking.get()
    }
    fn Duration(&self) -> f64 {
        self.state.duration.get()
    }
    fn HasAttribute(&self, cx: &Cx, name: &str) -> bool {
        cx.ReadDoc(self.node, |document, index| document.Node(index).FindAttribute(name).is_some())
            .unwrap_or(false)
    }
    fn Attribute(&self, cx: &Cx, name: &str) -> Option<String> {
        cx.ReadDoc(self.node, |document, index| {
            document.Node(index).FindAttribute(name).map(|attribute| attribute.value.clone())
        })
        .flatten()
    }
    fn Autoplay(&self, cx: &Cx) -> bool {
        self.HasAttribute(cx, "autoplay")
    }
    fn Loop(&self, cx: &Cx) -> bool {
        self.HasAttribute(cx, "loop")
    }
    fn IsConnected(&self, cx: &Cx) -> bool {
        cx.ReadDoc(self.node, |document, index| document.IsConnectedToDocument(index))
            .unwrap_or(false)
    }
    /// HTMLMediaElement::muted (html_media_element.cc:3434-3448).
    fn Muted(&self, cx: &Cx) -> bool {
        cx.ReadDoc(self.node, |document, index| document.MediaMuted(index))
            .unwrap_or_else(|| self.state.muted.get())
    }
    /// HTMLMediaElement::EffectiveMediaVolume.
    fn EffectiveMediaVolume(&self, cx: &Cx) -> f64 {
        if self.Muted(cx) {
            0.0
        } else {
            self.state.volume.get()
        }
    }
    // HTMLMediaElement::SetPaused (:2919-2928).
    fn SetPaused(&self, cx: &Cx, paused: bool) {
        if cx.WithDoc(self.node, |document, index| document.SetMediaPaused(index, paused)).is_none() {
            self.state.paused.set(paused);
        }
    }
    // HTMLMediaElement::SetNetworkState (:4882-4898).
    fn SetNetworkStateValue(&self, cx: &Cx, state: MediaNetworkState) {
        if cx
            .WithDoc(self.node, |document, index| document.SetMediaNetworkState(index, state))
            .is_none()
        {
            self.state.network.set(state);
        }
    }
    // HTMLMediaElement::SetSeeking (:2788-2794).
    fn SetSeeking(&self, cx: &Cx, seeking: bool) {
        if cx.WithDoc(self.node, |document, index| document.SetMediaSeeking(index, seeking)).is_none() {
            self.state.seeking.set(seeking);
        }
    }
    fn SetSentStalledEvent(&self, cx: &Cx, sent: bool) {
        if cx
            .WithDoc(self.node, |document, index| document.SetMediaSentStalledEvent(index, sent))
            .is_none()
        {
            self.state.sent_stalled_event.set(sent);
        }
    }
    // HTMLMediaElement::SetShowPosterFlag (:2524-2533).
    fn SetShowPosterFlag(&mut self, cx: &Cx, value: bool) {
        match cx.ReadDoc(self.node, |document, index| document.SetMediaShowPoster(index, value)) {
            // UpdateLayoutObject: the LayoutVideo's display mode may change.
            Some(true) => {
                self.LayoutFactsChanged(cx);
                self.PresentToPage(cx, None);
            }
            Some(false) => {}
            None => self.state.show_poster.set(value),
        }
    }
    // HTMLMediaElement::SetError (:5422-5431).
    fn SetError(&mut self, error: Option<(MediaErrorCode, String)>) {
        match error {
            Some((code, message)) => {
                self.state.error.set(Some(code));
                *self.state.error_message.borrow_mut() = message;
            }
            None => {
                self.state.error.set(None);
                self.state.error_message.borrow_mut().clear();
            }
        }
        self.error_serial += 1;
    }

    // ---- events and promises ----

    // HTMLMediaElement::ScheduleNamedEvent (:984-996).
    fn ScheduleNamedEvent(&mut self, cx: &Cx, name: &'static str) {
        let generation = self.event_generation;
        let node = self.node;
        let weak = cx.Weak();
        (cx.host().post)(Box::new(move |runtime, realm| {
            let Some(owner) = weak.upgrade() else {
                return;
            };
            if owner.EventGeneration(node) != Some(generation) {
                return;
            }
            let dispatch = owner.host.dispatch_event.clone();
            dispatch(node, name, runtime, realm);
        }));
    }

    // HTMLSourceElement::ScheduleErrorEvent: `error` at the <source> on the
    // DOM manipulation task source (cancelled with the element's events).
    fn ScheduleSourceErrorEvent(&mut self, cx: &Cx, source: u64) {
        let generation = self.event_generation;
        let node = self.node;
        let weak = cx.Weak();
        (cx.host().post)(Box::new(move |runtime, realm| {
            let Some(owner) = weak.upgrade() else {
                return;
            };
            if owner.EventGeneration(node) != Some(generation) {
                return;
            }
            let dispatch = owner.host.dispatch_event.clone();
            dispatch(source, "error", runtime, realm);
        }));
    }

    // HTMLMediaElement::CancelPendingEventsAndCallbacks (:2152-2160).
    fn CancelPendingEventsAndCallbacks(&mut self) {
        self.event_generation += 1;
    }

    // HTMLMediaElement::ScheduleResolvePlayPromises (:4919-4941).
    fn ScheduleResolvePlayPromises(&mut self, cx: &Cx) {
        if self.play_promise_resolvers.is_empty() {
            return;
        }
        self.play_promise_resolve_list.append(&mut self.play_promise_resolvers);
        if self.resolve_task_active {
            return;
        }
        self.resolve_task_active = true;
        let node = self.node;
        let weak = cx.Weak();
        (cx.host().post)(Box::new(move |runtime, realm| {
            if let Some(owner) = weak.upgrade() {
                owner.With(node, |element, cx| {
                    if element.resolve_task_active {
                        element.resolve_task_active = false;
                        element.ResolveScheduledPlayPromises(cx);
                    }
                });
                owner.DeliverSettlements(runtime, realm);
            }
        }));
    }

    // HTMLMediaElement::ScheduleRejectPlayPromises (:4943-4968).
    fn ScheduleRejectPlayPromises(&mut self, cx: &Cx, code: PlayPromiseError) {
        if self.play_promise_resolvers.is_empty() {
            return;
        }
        self.play_promise_reject_list.append(&mut self.play_promise_resolvers);
        if self.reject_task_active {
            return;
        }
        self.reject_task_active = true;
        self.play_promise_error = code;
        let node = self.node;
        let weak = cx.Weak();
        (cx.host().post)(Box::new(move |runtime, realm| {
            if let Some(owner) = weak.upgrade() {
                owner.With(node, |element, cx| {
                    if element.reject_task_active {
                        element.reject_task_active = false;
                        element.RejectScheduledPlayPromises(cx);
                    }
                });
                owner.DeliverSettlements(runtime, realm);
            }
        }));
    }

    // HTMLMediaElement::ScheduleNotifyPlaying (:4970-4973).
    fn ScheduleNotifyPlaying(&mut self, cx: &Cx) {
        self.ScheduleNamedEvent(cx, "playing");
        self.ScheduleResolvePlayPromises(cx);
    }

    // :4975-4980.
    fn ResolveScheduledPlayPromises(&mut self, cx: &Cx) {
        for id in self.play_promise_resolve_list.drain(..) {
            cx.Settle(Settlement::Resolve(id));
        }
    }

    // :4982-5035.
    fn RejectScheduledPlayPromises(&mut self, cx: &Cx) {
        if self.play_promise_error == PlayPromiseError::NotSupported {
            self.RejectPlayPromisesInternal(cx, "NotSupportedError", "Failed to load because no supported source was found.");
            return;
        }
        let reason = match self.play_promise_error {
            PlayPromiseError::PausedPauseCalled => " by a call to pause()",
            PlayPromiseError::PausedEndOfPlayback => " by end of playback",
            PlayPromiseError::PausedRemovedFromDocument => " because the media was removed from the document",
            PlayPromiseError::NotSupported => "",
        };
        let message = format!("The play() request was interrupted{reason}. https://goo.gl/LdLk22");
        self.RejectPlayPromisesInternal(cx, "AbortError", &message);
    }

    // :5037-5047.
    fn RejectPlayPromises(&mut self, cx: &Cx, name: &'static str, message: &str) {
        self.play_promise_reject_list.append(&mut self.play_promise_resolvers);
        self.RejectPlayPromisesInternal(cx, name, message);
    }

    // :5049-5058.
    fn RejectPlayPromisesInternal(&mut self, cx: &Cx, name: &'static str, message: &str) {
        for id in self.play_promise_reject_list.drain(..) {
            cx.Settle(Settlement::Reject(id, name, message.to_owned()));
        }
    }

    // ---- load algorithm ----

    // HTMLMediaElement::InvokeLoadAlgorithm (:1101-1242).
    fn InvokeLoadAlgorithm(&mut self, cx: &Cx) {
        let old_playback_position = self.currentTime(cx);
        self.StopPeriodicTimers(cx);
        cx.CancelTimer(&mut self.load_timer);
        self.CancelDeferredLoad(cx);
        self.pending_load_action = false;
        if self.state.sent_stalled_event.get() {
            self.SetSentStalledEvent(cx, false);
        }
        self.state.have_fired_loaded_data.set(false);

        // 1 - Abort any already-running resource selection algorithm.
        self.state.load_state.set(MediaLoadState::WaitingForSource);
        self.state.current_source_node.set(None);

        // 3 - Settle the scheduled promise tasks now.
        if self.resolve_task_active {
            self.resolve_task_active = false;
            self.ResolveScheduledPlayPromises(cx);
        }
        if self.reject_task_active {
            self.reject_task_active = false;
            self.RejectScheduledPlayPromises(cx);
        }

        // 4 - Remove the pending tasks.
        self.CancelPendingEventsAndCallbacks();

        // 5 - abort.
        let network = self.NetworkState();
        if network == MediaNetworkState::Loading || network == MediaNetworkState::Idle {
            self.ScheduleNamedEvent(cx, "abort");
        }

        self.ResetMediaPlayerAndMediaSource(cx);

        // 6 - The media element's networkState is not NETWORK_EMPTY.
        if self.NetworkState() != MediaNetworkState::Empty {
            self.ScheduleNamedEvent(cx, "emptied");
            self.SetNetworkStateValue(cx, MediaNetworkState::Empty);
            self.state.ready.set(MediaReadyState::HaveNothing);
            self.state.ready_maximum.set(MediaReadyState::HaveNothing);
            self.state.network_maximum.set(MediaNetworkState::Empty);
            if !self.Paused() {
                self.SetPaused(cx, true);
                self.RejectPlayPromises(
                    cx,
                    "AbortError",
                    "The play() request was interrupted by a new load request. https://goo.gl/LdLk22",
                );
            }
            self.SetSeeking(cx, false);
            self.SetOfficialPlaybackPosition(cx, 0.0);
            if old_playback_position != 0.0 {
                self.ScheduleTimeupdateEvent(cx, false);
            }
        }

        // 7 - playbackRate = defaultPlaybackRate.
        let default_rate = self.state.default_playback_rate.get();
        let _ = self.setPlaybackRate(cx, default_rate);

        // 8 - error = null; can autoplay = true.
        self.SetError(None);
        self.state.can_autoplay.set(true);

        // 9 - The resource selection algorithm.
        self.InvokeResourceSelectionAlgorithm(cx);
    }

    // HTMLMediaElement::InvokeResourceSelectionAlgorithm (:1244-1276).
    fn InvokeResourceSelectionAlgorithm(&mut self, cx: &Cx) {
        self.SetNetworkStateValue(cx, MediaNetworkState::NoSource);
        self.SetShowPosterFlag(cx, true);
        self.played = Ranges::new();
        self.state.last_seek_time.set(0.0);
        self.state.duration.set(f64::NAN);
        self.ScheduleNextSourceChild(cx);
    }

    // :977-982.
    fn ScheduleNextSourceChild(&mut self, cx: &Cx) {
        self.pending_load_action = true;
        cx.CancelTimer(&mut self.load_timer);
        self.load_timer = Some(cx.StartTimer(self.node, TimerKind::Load, Duration::ZERO));
    }

    // :998-1009.
    fn LoadTimerFired(&mut self, cx: &Cx) {
        self.load_timer = None;
        if self.pending_load_action {
            if self.state.load_state.get() == MediaLoadState::LoadingFromSourceElement {
                self.LoadNextSourceChild(cx);
            } else {
                self.SelectMediaResource(cx);
            }
        }
        self.pending_load_action = false;
    }

    fn FirstSourceChild(&self, cx: &Cx) -> Option<u64> {
        cx.ReadDoc(self.node, |document, index| {
            document
                .Node(index)
                .Children()
                .iter()
                .copied()
                .find(|&child| document.IsHTMLSourceElement(child))
                .map(|child| document.Node(child).Id())
        })
        .flatten()
    }

    // HTMLMediaElement::SelectMediaResource (:1309-1405).
    fn SelectMediaResource(&mut self, cx: &Cx) {
        enum Mode {
            Attribute,
            Children,
        }
        let mode = if self.HasAttribute(cx, "src") {
            Mode::Attribute
        } else if let Some(source) = self.FirstSourceChild(cx) {
            self.state.next_child_node_to_consider.set(Some(source));
            self.state.current_source_node.set(None);
            Mode::Children
        } else {
            self.state.load_state.set(MediaLoadState::WaitingForSource);
            let ready = self.ReadyState();
            if self.player.is_none()
                || (ready < MediaReadyState::HaveFutureData && self.state.ready_maximum.get() < MediaReadyState::HaveFutureData)
            {
                self.SetNetworkStateValue(cx, MediaNetworkState::Empty);
            }
            return;
        };
        // 7 - NETWORK_LOADING; 8 - loadstart.
        self.SetNetworkStateValue(cx, MediaNetworkState::Loading);
        self.ScheduleNamedEvent(cx, "loadstart");
        match mode {
            Mode::Attribute => self.LoadSourceFromAttribute(cx),
            Mode::Children => self.LoadNextSourceChild(cx),
        }
    }

    // :1444-1468.
    fn LoadSourceFromAttribute(&mut self, cx: &Cx) {
        self.state.load_state.set(MediaLoadState::LoadingFromSrcAttribute);
        let src = self.Attribute(cx, "src").unwrap_or_default();
        if src.is_empty() {
            self.MediaLoadingFailed(cx, NetworkState::FormatError, BuildElementErrorMessage("Empty src attribute"));
            return;
        }
        let Some(url) = self.CompleteURL(cx, &src) else {
            self.MediaLoadingFailed(cx, NetworkState::FormatError, BuildElementErrorMessage("Media load rejected by URL safety check"));
            return;
        };
        self.LoadResource(cx, url, String::new());
    }

    // Document::CompleteURL + IsSafeToLoadURL's validity check.
    fn CompleteURL(&self, cx: &Cx, value: &str) -> Option<url::Url> {
        let value = value.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{000c}'));
        cx.ReadDoc(self.node, |document, _| document.CompleteURLValue(value).ParsedURL().cloned())
            .flatten()
    }

    // :1470-1483.
    fn LoadNextSourceChild(&mut self, cx: &Cx) {
        let Some((url, content_type)) = self.SelectNextSourceChild(cx, true) else {
            self.WaitForSourceChange(cx);
            return;
        };
        self.ResetMediaPlayerAndMediaSource(cx);
        self.state.load_state.set(MediaLoadState::LoadingFromSourceElement);
        self.LoadResource(cx, url, content_type);
    }

    // HTMLMediaElement::LoadResource (:1485-1614).
    fn LoadResource(&mut self, cx: &Cx, url: url::Url, content_type: String) {
        self.SetNetworkStateValue(cx, MediaNetworkState::Loading);
        *self.state.current_src.borrow_mut() = Some(Rc::new(url.clone()));
        *self.state.current_src_after_redirects.borrow_mut() = None;
        self.StartProgressEventTimer(cx);
        if cx.host().playback.can_load(url.as_str(), &content_type) {
            let preload = self.EffectivePreloadType(cx);
            if url.scheme() != "blob" && preload == Preload::None {
                self.DeferLoad(cx);
            } else {
                self.StartPlayerLoad(cx);
            }
        } else {
            self.MediaLoadingFailed(cx, NetworkState::FormatError, BuildElementErrorMessage("Unable to load URL due to content type"));
        }
    }

    // HTMLMediaElement::StartPlayerLoad (:1690-1834).
    fn StartPlayerLoad(&mut self, cx: &Cx) {
        let Some(url) = self.state.current_src.borrow().clone() else {
            return;
        };
        // Filter out user:pass (not used for media fetches).
        let mut request_url = (*url).clone();
        let _ = request_url.set_username("");
        let _ = request_url.set_password(None);
        let id = cx.owner.next_player.get();
        cx.owner.next_player.set(id + 1);
        let Some(mut player) = cx.host().playback.create_player(WebMediaPlayerParams {
            id,
            devices: cx.host().devices.clone(),
            notifications: cx.owner.Notifications().clone(),
            audio_source_provider: self.provider.get_or_init(WebAudioSourceProviderImpl::new).clone(),
            is_video: self.is_video,
        }) else {
            self.MediaLoadingFailed(cx, NetworkState::FormatError, BuildElementErrorMessage("Player load failure: error creating media player"));
            return;
        };
        cx.owner.players.borrow_mut().insert(id, self.node);
        self.InstallPlayerLayout();
        player.SetVolume(self.EffectiveMediaVolume(cx));
        player.SetPreload(self.EffectivePreloadType(cx));
        player.SetPreservesPitch(self.preserves_pitch);
        let (source, calls) = player.Load(request_url.to_string());
        let referrer = cx
            .Document()
            .and_then(|document| document.try_borrow().ok().map(|owner| owner.GetDocument().DocumentURL().to_owned()))
            .unwrap_or_default();
        // The element's CORS settings attribute (HTMLMediaElement::
        // CorsMode): no attribute fetches without CORS (the frame may then
        // taint), use-credentials sends credentials.
        let cors = self
            .Attribute(cx, "crossorigin")
            .map(|mode| mode.trim().eq_ignore_ascii_case("use-credentials"));
        self.loader = Some(MediaResourceLoader::new(request_url.to_string(), referrer, source, cors));
        self.player = Some(player);
        self.player_id = id;
        // VideoFrameCallbackRequesterImpl::OnWebMediaPlayerCreated: pending
        // callbacks ask the new player for its next presented frame.
        if !self.video_frame_callbacks.is_empty() {
            self.video_frame_callback_requested = true;
        }
        self.RunClientCalls(cx, calls);
    }

    // :1836-1843.
    fn SetPlayerPreload(&mut self, cx: &Cx) {
        let preload = self.EffectivePreloadType(cx);
        if let Some(player) = &mut self.player {
            player.SetPreload(preload);
        }
        if self.state.deferred_load_state.get() != MediaDeferredLoadState::NotDeferred && preload != Preload::None {
            self.StartDeferredLoad(cx);
        }
    }

    // :1849-1863.
    fn DeferLoad(&mut self, cx: &Cx) {
        self.ChangeNetworkStateFromLoadingToIdle(cx);
        self.deferred_load_timer = Some(cx.StartTimer(self.node, TimerKind::DeferredLoad, Duration::ZERO));
        self.state.deferred_load_state.set(MediaDeferredLoadState::WaitingForStopDelayingLoadEventTask);
    }

    // :1865-1868.
    fn CancelDeferredLoad(&mut self, cx: &Cx) {
        cx.CancelTimer(&mut self.deferred_load_timer);
        self.state.deferred_load_state.set(MediaDeferredLoadState::NotDeferred);
    }

    // :1870-1888.
    fn ExecuteDeferredLoad(&mut self, cx: &Cx) {
        self.CancelDeferredLoad(cx);
        self.SetNetworkStateValue(cx, MediaNetworkState::Loading);
        self.StartProgressEventTimer(cx);
        self.StartPlayerLoad(cx);
    }

    // :1890-1899.
    fn StartDeferredLoad(&mut self, cx: &Cx) {
        match self.state.deferred_load_state.get() {
            MediaDeferredLoadState::WaitingForTrigger => self.ExecuteDeferredLoad(cx),
            MediaDeferredLoadState::ExecuteOnStopDelayingLoadEventTask => {}
            _ => self
                .state
                .deferred_load_state
                .set(MediaDeferredLoadState::ExecuteOnStopDelayingLoadEventTask),
        }
    }

    // :1901-1910.
    fn DeferredLoadTimerFired(&mut self, cx: &Cx) {
        self.deferred_load_timer = None;
        if self.state.deferred_load_state.get() == MediaDeferredLoadState::ExecuteOnStopDelayingLoadEventTask {
            self.ExecuteDeferredLoad(cx);
            return;
        }
        self.state.deferred_load_state.set(MediaDeferredLoadState::WaitingForTrigger);
    }

    // HTMLMediaElement::PreloadType (:3086-3122).
    fn PreloadType(&self, cx: &Cx) -> Preload {
        let preload = self.Attribute(cx, "preload");
        match preload.as_deref() {
            Some(value) if value.eq_ignore_ascii_case("none") => Preload::None,
            Some(value) if value.eq_ignore_ascii_case("metadata") => Preload::MetaData,
            Some(value) if value.eq_ignore_ascii_case("auto") || value.is_empty() => Preload::Auto,
            _ => Preload::MetaData,
        }
    }

    // :3128-3137.
    fn EffectivePreloadType(&self, cx: &Cx) -> Preload {
        if self.Autoplay(cx) && !self.IsGestureNeededForPlayback(cx) {
            return Preload::Auto;
        }
        let preload = self.PreloadType(cx);
        if self.state.ignore_preload_none.get() && preload == Preload::None {
            return Preload::MetaData;
        }
        preload
    }

    // :2660-2664.
    fn SetIgnorePreloadNone(&mut self, cx: &Cx) {
        self.state.ignore_preload_none.set(true);
        self.SetPlayerPreload(cx);
    }

    // :2052-2059.
    fn StartProgressEventTimer(&mut self, cx: &Cx) {
        if self.progress_timer.is_some() {
            return;
        }
        self.previous_progress_time = Instant::now();
        self.progress_timer = Some(cx.StartTimer(self.node, TimerKind::Progress, PROGRESS_EVENT_INTERVAL));
    }

    // :2061-2079.
    fn WaitForSourceChange(&mut self, cx: &Cx) {
        self.StopPeriodicTimers(cx);
        self.state.load_state.set(MediaLoadState::WaitingForSource);
        self.SetNetworkStateValue(cx, MediaNetworkState::NoSource);
        self.SetShowPosterFlag(cx, true);
    }

    // :2081-2123.
    fn NoneSupported(&mut self, cx: &Cx, message: String) {
        self.StopPeriodicTimers(cx);
        self.state.load_state.set(MediaLoadState::WaitingForSource);
        self.state.current_source_node.set(None);
        self.SetError(Some((MediaErrorCode::SourceNotSupported, message)));
        self.SetNetworkStateValue(cx, MediaNetworkState::NoSource);
        self.SetShowPosterFlag(cx, true);
        self.ScheduleNamedEvent(cx, "error");
        self.ScheduleRejectPlayPromises(cx, PlayPromiseError::NotSupported);
    }

    // :2125-2150.
    fn MediaEngineError(&mut self, cx: &Cx, code: MediaErrorCode, message: String) {
        self.StopPeriodicTimers(cx);
        self.state.load_state.set(MediaLoadState::WaitingForSource);
        self.SetError(Some((code, message)));
        self.ScheduleNamedEvent(cx, "error");
        self.SetNetworkStateValue(cx, MediaNetworkState::Idle);
        self.state.current_source_node.set(None);
    }

    // HTMLMediaElement::MediaLoadingFailed (:2166-2239).
    fn MediaLoadingFailed(&mut self, cx: &Cx, error: NetworkState, message: String) {
        self.StopPeriodicTimers(cx);
        if self.ReadyState() < MediaReadyState::HaveMetadata
            && self.state.load_state.get() == MediaLoadState::LoadingFromSourceElement
        {
            if let Some(source) = self.state.current_source_node.get() {
                self.ScheduleSourceErrorEvent(cx, source);
            }
            if self.HavePotentialSourceChild(cx) {
                self.ScheduleNextSourceChild(cx);
            } else {
                self.WaitForSourceChange(cx);
            }
            return;
        }
        if error == NetworkState::NetworkError && self.ReadyState() >= MediaReadyState::HaveMetadata {
            self.MediaEngineError(cx, MediaErrorCode::Network, message);
        } else if error == NetworkState::DecodeError {
            self.MediaEngineError(cx, MediaErrorCode::Decode, message);
        } else if (error == NetworkState::FormatError || error == NetworkState::NetworkError)
            && self.state.load_state.get() == MediaLoadState::LoadingFromSrcAttribute
        {
            if message.is_empty() {
                let reason = if error == NetworkState::FormatError { "Format error" } else { "Network error" };
                self.NoneSupported(cx, BuildElementErrorMessage(reason));
            } else {
                self.NoneSupported(cx, message);
            }
        }
    }

    // HTMLMediaElement::SetNetworkState(WebMediaPlayer::NetworkState)
    // (:2241-2276).
    fn NetworkStateChanged(&mut self, cx: &Cx) {
        let Some(state) = self.player.as_ref().map(|player| player.GetNetworkState()) else {
            return;
        };
        match state {
            NetworkState::Empty => self.SetNetworkStateValue(cx, MediaNetworkState::Empty),
            NetworkState::FormatError | NetworkState::NetworkError | NetworkState::DecodeError => {
                let message = self
                    .player
                    .as_ref()
                    .map(|player| player.GetErrorMessage().to_owned())
                    .unwrap_or_default();
                self.MediaLoadingFailed(cx, state, message);
            }
            NetworkState::Idle => {
                // network_state_ > kNetworkIdle: LOADING or NO_SOURCE.
                if matches!(self.NetworkState(), MediaNetworkState::Loading | MediaNetworkState::NoSource) {
                    self.ChangeNetworkStateFromLoadingToIdle(cx);
                } else {
                    self.SetNetworkStateValue(cx, MediaNetworkState::Idle);
                }
            }
            NetworkState::Loading => {
                let current = self.NetworkState();
                if current == MediaNetworkState::Empty || current == MediaNetworkState::Idle || current == MediaNetworkState::NoSource {
                    self.StartProgressEventTimer(cx);
                }
                self.SetNetworkStateValue(cx, MediaNetworkState::Loading);
            }
            NetworkState::Loaded => {
                if self.NetworkState() != MediaNetworkState::Idle {
                    self.ChangeNetworkStateFromLoadingToIdle(cx);
                }
            }
        }
    }

    // :2278-2293.
    fn ChangeNetworkStateFromLoadingToIdle(&mut self, cx: &Cx) {
        cx.CancelTimer(&mut self.progress_timer);
        if self.player.as_ref().is_some_and(|player| player.DidLoadingProgress()) {
            self.ScheduleNamedEvent(cx, "progress");
        }
        self.ScheduleNamedEvent(cx, "suspend");
        self.SetNetworkStateValue(cx, MediaNetworkState::Idle);
    }

    // HTMLMediaElement::SetReadyState (:2299-2522).
    fn SetReadyState(&mut self, cx: &Cx, new_state: MediaReadyState) {
        let was_potentially_playing = self.PotentiallyPlaying(cx);
        let old_state = self.ReadyState();
        if new_state == old_state {
            return;
        }
        self.state.ready.set(new_state);

        if old_state < MediaReadyState::HaveMetadata && new_state >= MediaReadyState::HaveMetadata {
            if let Some(after) = self.player.as_ref().and_then(|player| player.GetSrcAfterRedirects()) {
                *self.state.current_src_after_redirects.borrow_mut() = url::Url::parse(&after).ok().map(Rc::new);
            }
            self.NetworkStateChanged(cx);
        }
        if new_state > self.state.ready_maximum.get() {
            self.state.ready_maximum.set(new_state);
        }
        if self.NetworkState() == MediaNetworkState::Empty {
            return;
        }
        let ready = self.ReadyState();
        if self.Seeking() {
            if was_potentially_playing && ready < MediaReadyState::HaveFutureData {
                self.ScheduleNamedEvent(cx, "waiting");
            }
            if ready >= MediaReadyState::HaveCurrentData {
                self.FinishSeek(cx);
            }
        } else if was_potentially_playing && ready < MediaReadyState::HaveFutureData {
            let position = self.CurrentPlaybackPosition();
            self.SetOfficialPlaybackPosition(cx, position);
            self.ScheduleTimeupdateEvent(cx, false);
            self.ScheduleNamedEvent(cx, "waiting");
        }

        if ready >= MediaReadyState::HaveMetadata && old_state < MediaReadyState::HaveMetadata {
            let earliest = self.EarliestPossiblePosition();
            self.SetOfficialPlaybackPosition(cx, earliest);
            let duration = self.player.as_ref().map_or(f64::NAN, |player| player.Duration());
            self.state.duration.set(duration);
            self.ScheduleNamedEvent(cx, "durationchange");
            if self.is_video {
                // The metadata's natural size reaches the LayoutVideo
                // (videoWidth / videoHeight hold from here on).
                self.UpdateNaturalSize(cx);
                self.PresentToPage(cx, None);
                self.ScheduleNamedEvent(cx, "resize");
            }
            self.ScheduleNamedEvent(cx, "loadedmetadata");
            let start = self.state.default_playback_start_position.get();
            if start > 0.0 {
                self.Seek(cx, start);
            }
            self.state.default_playback_start_position.set(0.0);
        }

        let is_potentially_playing = self.PotentiallyPlaying(cx);
        let ready = self.ReadyState();
        if ready >= MediaReadyState::HaveCurrentData
            && old_state < MediaReadyState::HaveCurrentData
            && !self.state.have_fired_loaded_data.get()
        {
            let position = self.CurrentPlaybackPosition();
            self.SetOfficialPlaybackPosition(cx, position);
            self.state.have_fired_loaded_data.set(true);
            self.ScheduleNamedEvent(cx, "loadeddata");
        }
        if ready == MediaReadyState::HaveFutureData && old_state <= MediaReadyState::HaveCurrentData {
            self.ScheduleNamedEvent(cx, "canplay");
            if is_potentially_playing {
                self.ScheduleNotifyPlaying(cx);
            }
        }
        if ready == MediaReadyState::HaveEnoughData && old_state < MediaReadyState::HaveEnoughData {
            if old_state <= MediaReadyState::HaveCurrentData {
                self.ScheduleNamedEvent(cx, "canplay");
                if is_potentially_playing {
                    self.ScheduleNotifyPlaying(cx);
                }
            }
            if self.RequestAutoplayByAttribute(cx) {
                self.SetPaused(cx, false);
                self.SetShowPosterFlag(cx, false);
                self.ScheduleNamedEvent(cx, "play");
                self.ScheduleNotifyPlaying(cx);
                self.state.can_autoplay.set(false);
            }
            self.ScheduleNamedEvent(cx, "canplaythrough");
        }
        self.UpdatePlayState(cx, None);
    }

    // :2540-2595.
    fn ProgressEventTimerFired(&mut self, cx: &Cx) {
        // Repeating: re-arm first.
        self.progress_timer = Some(cx.StartTimer(self.node, TimerKind::Progress, PROGRESS_EVENT_INTERVAL));
        if self.NetworkState() != MediaNetworkState::Loading {
            return;
        }
        if self.player.as_ref().is_some_and(|player| player.DidLoadingProgress()) {
            self.ScheduleNamedEvent(cx, "progress");
            self.previous_progress_time = Instant::now();
            if self.state.sent_stalled_event.get() {
                self.SetSentStalledEvent(cx, false);
            }
        } else if self.previous_progress_time.elapsed() > STALLED_NOTIFICATION_INTERVAL
            && !self.state.sent_stalled_event.get()
        {
            self.ScheduleNamedEvent(cx, "stalled");
            self.SetSentStalledEvent(cx, true);
        }
    }

    // :2597-2602.
    fn AddPlayedRange(&mut self, start: f64, end: f64) {
        self.played.Add(start, end);
    }

    // HTMLMediaElement::Seek (:2666-2745).
    fn Seek(&mut self, cx: &Cx, time: f64) {
        self.SetShowPosterFlag(cx, false);
        if self.player.is_none() || self.ReadyState() == MediaReadyState::HaveNothing {
            return;
        }
        self.SetIgnorePreloadNone(cx);
        let now = self.currentTime(cx);
        self.SetSeeking(cx, true);
        let mut time = time.min(self.Duration());
        time = time.max(self.EarliestPossiblePosition());
        if let Some(player) = &self.player {
            time = player.MediaTimeForTimeValue(time);
        }
        let seekable = self.SeekableInternal();
        if seekable.is_empty() {
            self.SetSeeking(cx, false);
            return;
        }
        time = seekable.Nearest(time, now);
        let last_seek_time = self.state.last_seek_time.get();
        if self.playing && last_seek_time < now {
            self.AddPlayedRange(last_seek_time, now);
        }
        self.state.last_seek_time.set(time);
        self.ScheduleNamedEvent(cx, "seeking");
        let calls = self.player.as_mut().map(|player| player.Seek(time)).unwrap_or_default();
        self.RunClientCalls(cx, calls);
    }

    // :2747-2766.
    fn FinishSeek(&mut self, cx: &Cx) {
        self.SetSeeking(cx, false);
        let position = self.CurrentPlaybackPosition();
        self.SetOfficialPlaybackPosition(cx, position);
        self.ScheduleTimeupdateEvent(cx, false);
        self.ScheduleNamedEvent(cx, "seeked");
    }

    // :2800-2806.
    fn EarliestPossiblePosition(&self) -> f64 {
        let seekable = self.SeekableInternal();
        if !seekable.is_empty() {
            return seekable.start(0);
        }
        self.CurrentPlaybackPosition()
    }

    // :2808-2826.
    fn CurrentPlaybackPosition(&self) -> f64 {
        if self.ReadyState() == MediaReadyState::HaveNothing {
            return 0.0;
        }
        self.player.as_ref().map_or(0.0, |player| player.CurrentTime())
    }

    // :2828-2851.
    fn OfficialPlaybackPosition(&mut self, cx: &Cx) -> f64 {
        let waiting_for_data = self.ReadyState() <= MediaReadyState::HaveCurrentData;
        if self.state.official_playback_position_needs_update.get() && !self.Paused() && !waiting_for_data {
            let position = self.CurrentPlaybackPosition();
            self.SetOfficialPlaybackPosition(cx, position);
        }
        self.state.official_playback_position.get()
    }

    // :2853-2880. The update re-arms after the current task (Blink: a
    // microtask).
    fn SetOfficialPlaybackPosition(&mut self, cx: &Cx, position: f64) {
        let duration = self.Duration();
        let official = if duration.is_nan() { position } else { duration.min(position) };
        self.state.official_playback_position.set(official);
        if !self.state.official_playback_position_needs_update.replace(false) {
            return;
        }
        let state = Rc::downgrade(&self.state);
        (cx.host().post)(Box::new(move |_, _| {
            if let Some(state) = state.upgrade() {
                state.official_playback_position_needs_update.set(true);
            }
        }));
    }

    // :2886-2897.
    fn currentTime(&mut self, cx: &Cx) -> f64 {
        let default_start = self.state.default_playback_start_position.get();
        if default_start != 0.0 {
            return default_start;
        }
        if self.Seeking() {
            return self.state.last_seek_time.get();
        }
        self.OfficialPlaybackPosition(cx)
    }

    // :2899-2909.
    fn setCurrentTime(&mut self, cx: &Cx, time: f64) {
        if self.ReadyState() == MediaReadyState::HaveNothing {
            self.state.default_playback_start_position.set(time);
        } else {
            self.Seek(cx, time);
        }
    }

    // :2936-2945.
    fn setDefaultPlaybackRate(&mut self, cx: &Cx, rate: f64) {
        if self.state.default_playback_rate.get() == rate || !IsValidPlaybackRate(rate) {
            return;
        }
        self.state.default_playback_rate.set(rate);
        self.ScheduleNamedEvent(cx, "ratechange");
    }

    // :2953-2991.
    fn setPlaybackRate(&mut self, cx: &Cx, rate: f64) -> Result<(), String> {
        if !IsValidPlaybackRate(rate) {
            return Err(format!("The provided playback rate ({rate}) is not in the supported playback range."));
        }
        if self.state.playback_rate.get() != rate {
            self.state.playback_rate.set(rate);
            self.ScheduleNamedEvent(cx, "ratechange");
        }
        if self.player.is_some() {
            let potentially_playing = self.PotentiallyPlaying(cx);
            if let Some(player) = &mut self.player {
                if potentially_playing {
                    player.SetRate(rate);
                }
            }
        }
        Ok(())
    }

    // :2998-3003 (playback is always forward).
    fn ended(&self, cx: &Cx) -> bool {
        self.EndedPlayback(cx, false) && self.state.playback_rate.get() >= 0.0
    }

    // ---- autoplay policy (kDocumentUserActivationRequired) ----

    // AutoplayPolicy::IsLockedPendingUserGesture (autoplay_policy.cc:
    // 336-341) with IsDocumentAllowedToPlay (:82-119): the frame's sticky
    // user activation.
    fn IsLockedPendingUserGesture(&self, cx: &Cx) -> bool {
        !(cx.host().user_activation)().has_been_active
    }

    // AutoplayPolicy::IsEligibleForAutoplayMuted (:185-196): a muted video.
    fn IsEligibleForAutoplayMuted(&self, cx: &Cx) -> bool {
        self.is_video && self.EffectiveMediaVolume(cx) == 0.0
    }

    // AutoplayPolicy::IsGestureNeededForPlayback (:350-357).
    fn IsGestureNeededForPlayback(&self, cx: &Cx) -> bool {
        if !self.IsLockedPendingUserGesture(cx) {
            return false;
        }
        !self.IsEligibleForAutoplayMuted(cx)
    }

    // AutoplayPolicy::ShouldAutoplay (:454-461).
    fn ShouldAutoplay(&self, cx: &Cx) -> bool {
        self.state.can_autoplay.get() && self.Paused() && self.Autoplay(cx)
    }

    // AutoplayPolicy::RequestAutoplayByAttribute (:248-269). Muted video
    // autoplay starts at once (Blink waits for visibility).
    fn RequestAutoplayByAttribute(&self, cx: &Cx) -> bool {
        if !self.ShouldAutoplay(cx) {
            return false;
        }
        !self.IsGestureNeededForPlayback(cx)
    }

    // AutoplayPolicy::RequestPlay (:290-317).
    fn RequestPlay(&self, cx: &Cx) -> Option<&'static str> {
        let activation = (cx.host().user_activation)();
        if !activation.is_active && self.IsGestureNeededForPlayback(cx) {
            return Some("NotAllowedError");
        }
        None
    }

    // AutoplayPolicy::RequestAutoplayUnmute (:223-246).
    fn RequestAutoplayUnmute(&self, cx: &Cx) -> bool {
        let was_autoplaying_muted = !self.Paused() && self.is_video && self.IsLockedPendingUserGesture(cx);
        if was_autoplaying_muted && self.IsGestureNeededForPlayback(cx) {
            return false;
        }
        true
    }

    // ---- play / pause ----

    // HTMLMediaElement::playForBindings + Play (:3139-3207): None, or the
    // exception code the promise rejects with at once.
    fn Play(&mut self, cx: &Cx, promise: Option<u64>) -> Option<(&'static str, String)> {
        if let Some(promise) = promise {
            self.play_promise_resolvers.push(promise);
        }
        let result = (|| {
            if let Some(code) = self.RequestPlay(cx) {
                if !self.Paused() {
                    self.PlayInternal(cx);
                    return None;
                }
                return Some((
                    code,
                    "play() failed because the user didn't interact with the document first. https://goo.gl/xX8pDD".to_owned(),
                ));
            }
            if self.state.error.get() == Some(MediaErrorCode::SourceNotSupported) {
                return Some((
                    "NotSupportedError",
                    "The element has no supported sources.".to_owned(),
                ));
            }
            self.PlayInternal(cx);
            None
        })();
        if result.is_some() && promise.is_some() {
            self.play_promise_resolvers.pop();
        }
        result
    }

    // HTMLMediaElement::PlayInternal (:3209-3254).
    fn PlayInternal(&mut self, cx: &Cx) {
        if self.NetworkState() == MediaNetworkState::Empty {
            self.InvokeResourceSelectionAlgorithm(cx);
        }
        if self.EndedPlayback(cx, true) {
            self.Seek(cx, 0.0);
        }
        if self.Paused() {
            self.SetPaused(cx, false);
            self.SetShowPosterFlag(cx, false);
            self.ScheduleNamedEvent(cx, "play");
            if self.ReadyState() <= MediaReadyState::HaveCurrentData {
                self.ScheduleNamedEvent(cx, "waiting");
            } else if self.ReadyState() >= MediaReadyState::HaveFutureData {
                self.ScheduleNotifyPlaying(cx);
            }
        } else if self.ReadyState() >= MediaReadyState::HaveFutureData {
            self.ScheduleResolvePlayPromises(cx);
        }
        self.state.can_autoplay.set(false);
        self.SetIgnorePreloadNone(cx);
        self.UpdatePlayState(cx, None);
    }

    // :3256-3261.
    fn pause(&mut self, cx: &Cx) {
        self.PauseInternal(cx, PauseReason::PauseCalled);
    }

    // HTMLMediaElement::PauseInternal (:3263-3286).
    fn PauseInternal(&mut self, cx: &Cx, reason: PauseReason) {
        if self.NetworkState() == MediaNetworkState::Empty {
            self.InvokeResourceSelectionAlgorithm(cx);
        }
        self.state.can_autoplay.set(false);
        if !self.Paused() {
            self.SetPaused(cx, true);
            self.ScheduleTimeupdateEvent(cx, false);
            self.ScheduleNamedEvent(cx, "pause");
            let position = self.CurrentPlaybackPosition();
            self.SetOfficialPlaybackPosition(cx, position);
            let error = match reason {
                PauseReason::PauseCalled => PlayPromiseError::PausedPauseCalled,
                PauseReason::EndOfPlayback => PlayPromiseError::PausedEndOfPlayback,
                PauseReason::RemovedFromDocument => PlayPromiseError::PausedRemovedFromDocument,
            };
            self.ScheduleRejectPlayPromises(cx, error);
        }
        self.UpdatePlayState(cx, Some(reason));
    }

    // :3292-3299.
    fn setPreservesPitch(&mut self, preserves_pitch: bool) {
        self.preserves_pitch = preserves_pitch;
        if let Some(player) = &mut self.player {
            player.SetPreservesPitch(preserves_pitch);
        }
    }

    // HTMLMediaElement::setVolume (:3392-3432).
    fn setVolume(&mut self, cx: &Cx, volume: f64) -> Result<(), String> {
        if self.state.volume.get() == volume {
            return Ok(());
        }
        if !(0.0..=1.0).contains(&volume) {
            return Err(format!(
                "The volume provided ({volume}) is outside the range [0, 1]."
            ));
        }
        self.state.volume.set(volume);
        self.ScheduleNamedEvent(cx, "volumechange");
        if self.EffectiveMediaVolume(cx) != 0.0 && !self.RequestAutoplayUnmute(cx) {
            self.pause(cx);
        }
        if self.EffectiveMediaVolume(cx) != 0.0 && self.PotentiallyPlaying(cx) {
            self.state.was_always_muted.set(false);
        }
        let effective = self.EffectiveMediaVolume(cx);
        if let Some(player) = &mut self.player {
            player.SetVolume(effective);
        }
        Ok(())
    }

    // HTMLMediaElement::setMuted (:3450-3484).
    fn setMuted(&mut self, cx: &Cx, muted: bool) {
        let was_muted = self.Muted(cx);
        if self.state.muted_default_state_enabled.get() {
            self.state.muted_is_default.set(false);
        }
        self.state.muted.set(muted);
        if was_muted == self.Muted(cx) {
            return;
        }
        let _ = cx.WithDoc(self.node, |document, index| document.MediaMutedPseudoChanged(index));
        self.ScheduleNamedEvent(cx, "volumechange");
        if self.EffectiveMediaVolume(cx) != 0.0 && !self.RequestAutoplayUnmute(cx) {
            self.pause(cx);
        }
        if self.EffectiveMediaVolume(cx) != 0.0 && self.PotentiallyPlaying(cx) {
            self.state.was_always_muted.set(false);
        }
        let effective = self.EffectiveMediaVolume(cx);
        if let Some(player) = &mut self.player {
            player.SetVolume(effective);
        }
    }

    // :3508-3514.
    fn StartPlaybackProgressTimer(&mut self, cx: &Cx) {
        if self.playback_progress_timer.is_some() {
            return;
        }
        self.previous_progress_time = Instant::now();
        self.playback_progress_timer = Some(cx.StartTimer(
            self.node,
            TimerKind::PlaybackProgress,
            MAX_TIMEUPDATE_EVENT_FREQUENCY,
        ));
    }

    // :3516-3536.
    fn PlaybackProgressTimerFired(&mut self, cx: &Cx) {
        self.playback_progress_timer = Some(cx.StartTimer(
            self.node,
            TimerKind::PlaybackProgress,
            MAX_TIMEUPDATE_EVENT_FREQUENCY,
        ));
        if !self.Seeking() {
            self.ScheduleTimeupdateEvent(cx, true);
        }
    }

    // HTMLMediaElement::ScheduleTimeupdateEvent (:3538-3561).
    fn ScheduleTimeupdateEvent(&mut self, cx: &Cx, periodic_event: bool) {
        let media_time = self.CurrentPlaybackPosition();
        let last = self.state.last_timeupdate_event_media_time.get();
        let media_time_has_progressed = if last.is_nan() { media_time != 0.0 } else { media_time != last };
        if periodic_event && !media_time_has_progressed {
            return;
        }
        self.ScheduleNamedEvent(cx, "timeupdate");
        self.state.last_timeupdate_event_media_time.set(media_time);
        if !periodic_event && self.playback_progress_timer.is_some() {
            cx.CancelTimer(&mut self.playback_progress_timer);
            self.playback_progress_timer = Some(cx.StartTimer(
                self.node,
                TimerKind::PlaybackProgress,
                MAX_TIMEUPDATE_EVENT_FREQUENCY,
            ));
        }
    }

    // ---- source children ----

    // :3816-3828.
    fn HavePotentialSourceChild(&mut self, cx: &Cx) -> bool {
        let current = self.state.current_source_node.get();
        let next = self.state.next_child_node_to_consider.get();
        let found = self.SelectNextSourceChild(cx, false).is_some();
        self.state.current_source_node.set(current);
        self.state.next_child_node_to_consider.set(next);
        found
    }

    // HTMLMediaElement::SelectNextSourceChild (:3830-3939): the next
    // usable <source>'s URL and type.
    fn SelectNextSourceChild(&mut self, cx: &Cx, complain: bool) -> Option<(url::Url, String)> {
        let Some(next) = self.state.next_child_node_to_consider.get() else {
            return None;
        };
        // The element's children (id, is <source>, src, type) from `next`.
        let candidates = cx
            .ReadDoc(self.node, |document, index| {
                let children = document.Node(index).Children();
                let start = children.iter().position(|&child| document.Node(child).Id() == next);
                let Some(start) = start else {
                    return Vec::new();
                };
                children[start..]
                    .iter()
                    .map(|&child| {
                        let node = document.Node(child);
                        let is_source = document.IsHTMLSourceElement(child);
                        let src = node.FindAttribute("src").map(|attribute| attribute.value.clone());
                        let kind = node.FindAttribute("type").map(|attribute| attribute.value.clone());
                        let url = src
                            .as_deref()
                            .filter(|src| !src.is_empty())
                            .and_then(|src| document.CompleteURLValue(src).ParsedURL().cloned());
                        (node.Id(), is_source, src, kind, url)
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut chosen: Option<(u64, url::Url, String)> = None;
        let mut after: Option<u64> = None;
        for (position, (id, is_source, src, kind, url)) in candidates.iter().enumerate() {
            if !is_source {
                continue;
            }
            let usable = (|| {
                if src.as_deref().is_none_or(str::is_empty) {
                    return None;
                }
                let url = url.clone()?;
                let mut kind = kind.clone().unwrap_or_default();
                if kind.is_empty() && url.scheme() == "data" {
                    kind = mime_util::MimeTypeFromDataURL(url.as_str());
                }
                if !kind.is_empty()
                    && cx.host().playback.supports_type(&kind)
                        == mime_util::SupportsType::NotSupported
                {
                    return None;
                }
                Some((url, kind))
            })();
            match usable {
                Some((url, kind)) => {
                    chosen = Some((*id, url, kind));
                    after = candidates.get(position + 1).map(|candidate| candidate.0);
                    break;
                }
                None => {
                    if complain {
                        self.ScheduleSourceErrorEvent(cx, *id);
                    }
                }
            }
        }
        match chosen {
            Some((id, url, kind)) => {
                self.state.current_source_node.set(Some(id));
                self.state.next_child_node_to_consider.set(after);
                Some((url, kind))
            }
            None => {
                self.state.current_source_node.set(None);
                self.state.next_child_node_to_consider.set(None);
                None
            }
        }
    }

    // HTMLMediaElement::SourceWasAdded (:3941-4004).
    fn SourceWasAdded(&mut self, cx: &Cx, source: u64) {
        if self.HasAttribute(cx, "src") {
            return;
        }
        if self.NetworkState() == MediaNetworkState::Empty {
            self.InvokeResourceSelectionAlgorithm(cx);
            self.state.next_child_node_to_consider.set(Some(source));
            return;
        }
        let next_sibling_of_current = self.state.current_source_node.get().and_then(|current| {
            cx.ReadDoc(self.node, |document, index| {
                let children = document.Node(index).Children();
                let position = children.iter().position(|&child| document.Node(child).Id() == current)?;
                children.get(position + 1).map(|&child| document.Node(child).Id())
            })
            .flatten()
        });
        if next_sibling_of_current == Some(source) {
            self.state.next_child_node_to_consider.set(Some(source));
            return;
        }
        if self.state.next_child_node_to_consider.get().is_some() {
            return;
        }
        if self.state.load_state.get() != MediaLoadState::WaitingForSource {
            return;
        }
        self.SetNetworkStateValue(cx, MediaNetworkState::Loading);
        self.state.next_child_node_to_consider.set(Some(source));
        self.ScheduleNextSourceChild(cx);
    }

    // HTMLMediaElement::SourceWasRemoved (:4006-4032).
    fn SourceWasRemoved(&mut self, source: u64) {
        let current = self.state.current_source_node.get();
        if Some(source) != current && Some(source) != self.state.next_child_node_to_consider.get() {
            return;
        }
        if Some(source) == self.state.next_child_node_to_consider.get() {
            // Blink continues after the current source; the removed node's
            // position is gone, so the next selection restarts after it.
            self.state.next_child_node_to_consider.set(None);
        } else {
            self.state.current_source_node.set(None);
        }
    }

    // ---- player callbacks ----

    fn RunClientCalls(&mut self, cx: &Cx, calls: Vec<ClientCall>) {
        for call in calls {
            match call {
                ClientCall::NetworkStateChanged => self.NetworkStateChanged(cx),
                ClientCall::ReadyStateChanged => {
                    if let Some(state) = self.player.as_ref().map(|player| player.GetReadyState()) {
                        self.SetReadyState(cx, ToWebReadyState(state));
                    }
                }
                ClientCall::TimeChanged => self.TimeChanged(cx),
                ClientCall::DurationChanged => self.DurationChanged(cx),
                // HTMLMediaElement::SizeChanged (:4151-4160): a video
                // element fires resize once it has metadata, and its
                // LayoutVideo takes the new natural size.
                ClientCall::SizeChanged => {
                    self.UpdateNaturalSize(cx);
                    if self.is_video && self.ReadyState() > MediaReadyState::HaveNothing {
                        self.ScheduleNamedEvent(cx, "resize");
                    }
                }
                // HTMLVideoElement::OnFirstFrame (html_video_element.cc:
                // 770-798): the frame is available, so the LayoutVideo may
                // leave the poster.
                ClientCall::FirstFrame => {
                    if let Some(layout) = self.layout.clone() {
                        layout.has_available_video_frame.set(true);
                        self.LayoutFactsChanged(cx);
                    }
                }
                // HTMLMediaElement::Repaint: the new frame to the element's
                // video layer.
                ClientCall::Repaint => {
                    let frame = self.player.as_mut().and_then(|player| player.TakePresentedFrame());
                    if self.is_video && frame.is_some() {
                        // The current frame drawImage reads.
                        *self.state.current_video_frame.borrow_mut() = frame.clone();
                    }
                    let presented = frame.is_some();
                    if self.is_video {
                        self.PresentToPage(cx, frame);
                    }
                    // VideoFrameCompositor's OnFramePresented callback
                    // (WebMediaPlayerImpl::RequestVideoFrameCallback is one
                    // shot): the requester hears of the new frame.
                    if self.is_video && presented && std::mem::take(&mut self.video_frame_callback_requested) {
                        self.OnRequestVideoFrameCallback(cx);
                    }
                }
            }
        }
        // A layout change without a frame (the size or flags changed on
        // their own).
        self.PresentToPage(cx, None);
    }

    // HTMLMediaElement::TimeChanged (:4034-4080).
    fn TimeChanged(&mut self, cx: &Cx) {
        let player_seeking = self.player.as_ref().is_some_and(|player| player.Seeking());
        if self.Seeking() && self.ReadyState() >= MediaReadyState::HaveCurrentData && !player_seeking {
            self.FinishSeek(cx);
        }
        let mut pause_reason = None;
        if self.EndedPlayback(cx, true) {
            if self.Loop(cx) {
                let earliest = self.EarliestPossiblePosition();
                self.Seek(cx, earliest);
            } else {
                self.ScheduleTimeupdateEvent(cx, false);
                if !self.Paused() {
                    self.OfficialPlaybackPosition(cx);
                    self.SetPaused(cx, true);
                    pause_reason = Some(PauseReason::EndOfPlayback);
                    self.ScheduleNamedEvent(cx, "pause");
                    self.ScheduleRejectPlayPromises(cx, PlayPromiseError::PausedEndOfPlayback);
                }
                self.ScheduleNamedEvent(cx, "ended");
            }
        }
        self.UpdatePlayState(cx, pause_reason);
    }

    // HTMLMediaElement::DurationChanged (:4082-4115).
    fn DurationChanged(&mut self, cx: &Cx) {
        let Some(new_duration) = self.player.as_ref().map(|player| player.Duration()) else {
            return;
        };
        let request_seek = self.CurrentPlaybackPosition() > new_duration;
        if self.Duration() == new_duration || (self.Duration().is_nan() && new_duration.is_nan()) {
            return;
        }
        self.state.duration.set(new_duration);
        self.ScheduleNamedEvent(cx, "durationchange");
        if request_seek {
            self.Seek(cx, new_duration);
        }
    }

    // :4161-4171.
    fn BufferedInternal(&self) -> Ranges {
        self.player.as_ref().map(|player| player.Buffered()).unwrap_or_default()
    }

    // :4177-4188.
    fn played(&mut self, cx: &Cx) -> Ranges {
        if self.playing {
            let time = self.currentTime(cx);
            let last_seek_time = self.state.last_seek_time.get();
            if time > last_seek_time {
                self.AddPlayedRange(last_seek_time, time);
            }
        }
        self.played.clone()
    }

    // :4190-4200.
    fn SeekableInternal(&self) -> Ranges {
        self.player.as_ref().map(|player| player.Seekable()).unwrap_or_default()
    }

    // :4206-4210.
    fn PotentiallyPlaying(&self, cx: &Cx) -> bool {
        self.ReadyState() >= MediaReadyState::HaveMetadata && self.CouldPlayIfEnoughData(cx)
    }

    // :4212-4214.
    fn CouldPlayIfEnoughData(&self, cx: &Cx) -> bool {
        !self.Paused() && !self.EndedPlayback(cx, false) && !self.StoppedDueToErrors()
    }

    // HTMLMediaElement::EndedPlayback (:4216-4238); `ignore_loop` is
    // LoopCondition::kIgnored.
    fn EndedPlayback(&self, cx: &Cx, ignore_loop: bool) -> bool {
        let duration = self.Duration();
        if duration.is_nan() || duration == f64::INFINITY {
            return false;
        }
        if self.ReadyState() < MediaReadyState::HaveMetadata {
            return false;
        }
        match &self.player {
            Some(player) => player.IsEnded() && (ignore_loop || !self.Loop(cx) || duration <= f64::EPSILON),
            None => false,
        }
    }

    // :4240-4248.
    fn StoppedDueToErrors(&self) -> bool {
        if self.ReadyState() >= MediaReadyState::HaveMetadata && self.state.error.get().is_some() {
            let seekable = self.SeekableInternal();
            let time = self.state.official_playback_position.get();
            if !seekable.Contain(time) {
                return true;
            }
        }
        false
    }

    // HTMLMediaElement::UpdatePlayState (:4250-4322).
    fn UpdatePlayState(&mut self, cx: &Cx, pause_reason: Option<PauseReason>) {
        let is_playing = self.player.as_ref().is_some_and(|player| !player.Paused());
        let should_be_playing = self.PotentiallyPlaying(cx);
        if should_be_playing && !self.Muted(cx) {
            self.state.was_always_muted.set(false);
        }
        if should_be_playing {
            if !is_playing {
                let rate = self.state.playback_rate.get();
                let volume = self.EffectiveMediaVolume(cx);
                if let Some(player) = &mut self.player {
                    player.SetRate(rate);
                    player.SetVolume(volume);
                    player.Play();
                }
                self.SetShowPosterFlag(cx, false);
            }
            self.StartPlaybackProgressTimer(cx);
            self.playing = true;
        } else {
            // Only a pause tells the WebMediaPlayer (a drop below
            // HAVE_FUTURE_DATA keeps the pipeline running to refill).
            if pause_reason.is_some() && self.ReadyState() >= MediaReadyState::HaveMetadata {
                if let Some(player) = &mut self.player {
                    player.Pause();
                }
            }
            cx.CancelTimer(&mut self.playback_progress_timer);
            self.playing = false;
            let time = self.currentTime(cx);
            let last_seek_time = self.state.last_seek_time.get();
            if time > last_seek_time {
                self.AddPlayedRange(last_seek_time, time);
            }
        }
    }

    // :4324-4331.
    fn StopPeriodicTimers(&mut self, cx: &Cx) {
        cx.CancelTimer(&mut self.progress_timer);
        cx.CancelTimer(&mut self.playback_progress_timer);
    }

    // HTMLMediaElement::ResetMediaPlayerAndMediaSource (:4758-4768) over
    // ClearMediaPlayerAndAudioSourceProviderClientWithoutLocking: the old
    // player shuts down; the element's provider keeps its client.
    fn ResetMediaPlayerAndMediaSource(&mut self, cx: &Cx) {
        if let Some(mut loader) = self.loader.take() {
            loader.Cancel();
        }
        if let Some(mut player) = self.player.take() {
            player.Shutdown();
        }
        if self.player_id != 0 {
            cx.owner.players.borrow_mut().remove(&self.player_id);
            self.player_id = 0;
        }
        self.OnWebMediaPlayerCleared(cx);
        self.ClearPlayerLayout(cx);
    }

    // HTMLMediaElement::OnRemovedFromDocumentTimerFired (:5060-5072).
    fn OnRemovedFromDocumentTimerFired(&mut self, cx: &Cx) {
        self.removed_timer = None;
        if self.IsConnected(cx) {
            return;
        }
        self.PauseInternal(cx, PauseReason::RemovedFromDocument);
    }

    // HTMLMediaElement::ParseAttribute(src) (:792-810).
    fn SrcAttributeChanged(&mut self, cx: &Cx, present: bool) {
        if present {
            self.state.ignore_preload_none.set(false);
            self.InvokeLoadAlgorithm(cx);
        }
    }

    // HTMLMediaElement::InsertedInto (:898-926).
    fn InsertedInto(&mut self, cx: &Cx) {
        if !self.IsConnected(cx) {
            return;
        }
        cx.CancelTimer(&mut self.removed_timer);
        let src = self.Attribute(cx, "src").unwrap_or_default();
        if !src.is_empty() && self.NetworkState() == MediaNetworkState::Empty {
            self.state.ignore_preload_none.set(false);
            self.InvokeLoadAlgorithm(cx);
        }
    }

    // HTMLMediaElement::RemovedFrom (:932-946).
    fn RemovedFrom(&mut self, cx: &Cx) {
        cx.CancelTimer(&mut self.removed_timer);
        self.removed_timer = Some(cx.StartTimer(self.node, TimerKind::RemovedFromDocument, Duration::ZERO));
    }

    // HTMLMediaElement::ContextDestroyed (:4393-4421).
    fn ContextDestroyed(&mut self, cx: &Cx) {
        self.CancelPendingEventsAndCallbacks();
        self.ResetMediaPlayerAndMediaSource(cx);
        self.StopPeriodicTimers(cx);
        cx.CancelTimer(&mut self.removed_timer);
        cx.CancelTimer(&mut self.load_timer);
        cx.CancelTimer(&mut self.deferred_load_timer);
        self.playing = false;
    }

    /// The bindings' MediaError: [code, message, identity] or null.
    fn ErrorValue(&self) -> HostValue {
        match self.state.error.get() {
            None => HostValue::Null(JavaScriptNull),
            Some(code) => {
                let code = match code {
                    MediaErrorCode::Aborted => 1,
                    MediaErrorCode::Network => 2,
                    MediaErrorCode::Decode => 3,
                    MediaErrorCode::SourceNotSupported => 4,
                };
                HostValue::Array(vec![
                    HostValue::Number(code as f64),
                    HostValue::String(self.state.error_message.borrow().clone()),
                    HostValue::Number(self.error_serial as f64),
                ])
            }
        }
    }
}

fn RangesValue(ranges: &Ranges) -> HostValue {
    HostValue::Array(
        ranges
            .Iter()
            .flat_map(|(start, end)| [HostValue::Number(start), HostValue::Number(end)])
            .collect(),
    )
}

/// The Window's media elements (each HTMLMediaElement's player side) and
/// its media task source.
pub struct WindowMediaElements {
    host: MediaElementHost,
    notifications: OnceCell<Arc<MediaNotificationQueue>>,
    elements: RefCell<HashMap<u64, MediaElement>>,
    players: RefCell<HashMap<u64, u64>>,
    next_player: Cell<u64>,
    dispatcher: RefCell<Option<JavaScriptFunction>>,
    settlements: RefCell<Vec<Settlement>>,
    /// A task that takes the posted notifications is queued.
    turn_posted: Cell<bool>,
    weak: RefCell<Weak<WindowMediaElements>>,
    /// The loaders' transport wake (posts on the media task source).
    network_wake: OnceCell<Wake>,
    /// The elements whose VideoFrameCallbackRequesterImpl::OnExecution is
    /// queued on the ScriptedAnimationController (vfc_execution_queue_),
    /// in scheduling order.
    video_frame_callback_queue: RefCell<Vec<u64>>,
}

impl WindowMediaElements {
    pub fn new(host: MediaElementHost) -> Rc<Self> {
        let media = Rc::new(Self {
            host,
            notifications: OnceCell::new(),
            elements: RefCell::new(HashMap::new()),
            players: RefCell::new(HashMap::new()),
            next_player: Cell::new(1),
            dispatcher: RefCell::new(None),
            settlements: RefCell::new(Vec::new()),
            turn_posted: Cell::new(false),
            weak: RefCell::new(Weak::new()),
            network_wake: OnceCell::new(),
            video_frame_callback_queue: RefCell::new(Vec::new()),
        });
        *media.weak.borrow_mut() = Rc::downgrade(&media);
        media
    }

    /// The document thread's wake, which the media and network threads
    /// call after posting (refreshed from the Window's current wake).
    fn RefreshWake(&self) {
        if let Some(queue) = self.notifications.get() {
            queue.SetWake((self.host.document_wake)());
        }
    }

    fn Notifications(&self) -> &Arc<MediaNotificationQueue> {
        self.notifications.get_or_init(|| {
            let queue = MediaNotificationQueue::new();
            queue.SetWake((self.host.document_wake)());
            queue
        })
    }

    fn NetworkWake(&self) -> &Wake {
        self.network_wake.get_or_init(|| {
            let queue = self.Notifications().clone();
            Arc::new(move || queue.Signal())
        })
    }

    fn Cx(&self) -> Cx<'_> {
        Cx { owner: self }
    }

    /// Run `step` on element `node` (created on first use when the node is
    /// a media element of the current Document).
    fn With<R>(&self, node: u64, step: impl FnOnce(&mut MediaElement, &Cx) -> R) -> Option<R> {
        if !self.elements.borrow().contains_key(&node) {
            let cx = self.Cx();
            let created = cx
                .ReadDoc(node, |document, index| {
                    document
                        .IsMediaElement(index)
                        .then(|| (document.MediaElementState(index), document.Node(index).IsHTMLElement("video")))
                })
                .flatten()?;
            self.elements
                .borrow_mut()
                .insert(node, MediaElement::new(node, created.0, created.1));
        }
        let mut elements = self.elements.borrow_mut();
        let element = elements.get_mut(&node)?;
        let cx = self.Cx();
        Some(step(element, &cx))
    }

    fn EventGeneration(&self, node: u64) -> Option<u64> {
        self.elements.borrow().get(&node).map(|element| element.event_generation)
    }

    /// The posted play() settlements, settled through the bootstrap's
    /// dispatcher (in a task).
    fn DeliverSettlements(&self, runtime: &mut dyn JavaScriptRuntime, realm: &JavaScriptRealm) {
        let settlements = std::mem::take(&mut *self.settlements.borrow_mut());
        if settlements.is_empty() {
            return;
        }
        let Some(dispatcher) = self.dispatcher.borrow().clone() else {
            return;
        };
        for settlement in settlements {
            let arguments = SettlementValue(&settlement);
            let _ = runtime.Call(realm, &dispatcher, &HostValue::default(), &arguments);
        }
    }

    // The settlements a native call returns for the bootstrap to settle
    // before it returns (Blink resolves them synchronously).
    fn TakeSettlementsValue(&self) -> HostValue {
        let settlements = std::mem::take(&mut *self.settlements.borrow_mut());
        HostValue::Array(
            settlements
                .iter()
                .map(|settlement| HostValue::Array(SettlementValue(settlement)))
                .collect(),
        )
    }

    fn TimerFired(&self, node: u64, kind: TimerKind) {
        self.With(node, |element, cx| match kind {
            TimerKind::Load => element.LoadTimerFired(cx),
            TimerKind::Progress => {
                if element.progress_timer.is_some() {
                    element.ProgressEventTimerFired(cx);
                }
            }
            TimerKind::PlaybackProgress => {
                if element.playback_progress_timer.is_some() {
                    element.PlaybackProgressTimerFired(cx);
                }
            }
            TimerKind::RemovedFromDocument => element.OnRemovedFromDocumentTimerFired(cx),
            TimerKind::DeferredLoad => element.DeferredLoadTimerFired(cx),
        });
        self.PostPendingSettlements();
    }

    fn PostPendingSettlements(&self) {
        if self.settlements.borrow().is_empty() {
            return;
        }
        let weak = self.weak.borrow().clone();
        (self.host.post)(Box::new(move |runtime, realm| {
            if let Some(owner) = weak.upgrade() {
                owner.DeliverSettlements(runtime, realm);
            }
        }));
    }

    /// The DOM's media lifecycle facts since the last drain, run in order
    /// (each is the hook Blink runs synchronously).
    pub fn ProcessLifecycle(&self) {
        let changes = {
            let Some(document) = (self.host.document)() else {
                return;
            };
            let Ok(owner) = document.try_borrow() else {
                return;
            };
            let queue = owner.GetDocument().AttributeLifecycle().clone();
            drop(owner);
            queue.TakeMediaLifecycleChanges()
        };
        for change in changes {
            match change {
                MediaLifecycleChange::SrcAttributeChanged { node, present } => {
                    self.With(node, |element, cx| element.SrcAttributeChanged(cx, present));
                }
                MediaLifecycleChange::Inserted(node) => {
                    self.With(node, |element, cx| element.InsertedInto(cx));
                }
                MediaLifecycleChange::Removed(node) => {
                    if self.elements.borrow().contains_key(&node) {
                        self.With(node, |element, cx| element.RemovedFrom(cx));
                    }
                }
                MediaLifecycleChange::SourceChanged { media, source, added } => {
                    if added {
                        self.With(media, |element, cx| element.SourceWasAdded(cx, source));
                    } else if self.elements.borrow().contains_key(&media) {
                        self.With(media, |element, _| element.SourceWasRemoved(source));
                    }
                }
            }
        }
    }

    /// Whether the media task source has work (the Window turn's
    /// cross-thread source check; never borrows a busy Document).
    pub fn HasPostedTasks(&self) -> bool {
        self.RefreshWake();
        if self.turn_posted.get() {
            return false;
        }
        if self.notifications.get().is_some_and(|queue| queue.HasPosted()) {
            return true;
        }
        self.LifecyclePending()
    }

    // Whether the DOM recorded media lifecycle facts (never waits for a
    // busy Document).
    fn LifecyclePending(&self) -> bool {
        let Some(document) = (self.host.document)() else {
            return false;
        };
        let pending = match document.try_borrow() {
            Ok(owner) => owner.GetDocument().AttributeLifecycle().HasMediaLifecycleChanges(),
            Err(_) => false,
        };
        pending
    }

    /// The cross-thread source's take: one task per pipeline notification
    /// (each PipelineImpl callback is its own main-thread task), one for
    /// the loaders' network wake, one for the DOM's lifecycle facts.
    pub fn PostTakenTasks(&self) {
        let weak = self.weak.borrow().clone();
        if self.LifecyclePending() {
            self.turn_posted.set(true);
            let weak = weak.clone();
            (self.host.post)(Box::new(move |runtime, realm| {
                if let Some(owner) = weak.upgrade() {
                    owner.turn_posted.set(false);
                    owner.ProcessLifecycle();
                    owner.DeliverSettlements(runtime, realm);
                }
            }));
        }
        let Some(notifications) = self.notifications.get() else { return };
        for notification in notifications.Take() {
            let weak = weak.clone();
            (self.host.post)(Box::new(move |runtime, realm| {
                if let Some(owner) = weak.upgrade() {
                    owner.RunPlayerNotification(notification.player, notification.notification);
                    owner.DeliverSettlements(runtime, realm);
                }
            }));
        }
        if notifications.TakeSignal() {
            (self.host.post)(Box::new(move |runtime, realm| {
                if let Some(owner) = weak.upgrade() {
                    owner.PollLoaders();
                    owner.DeliverSettlements(runtime, realm);
                }
            }));
        }
    }

    fn RunPlayerNotification(&self, player: u64, notification: PipelineNotification) {
        self.ProcessLifecycle();
        let Some(node) = self.players.borrow().get(&player).copied() else {
            return;
        };
        self.With(node, |element, cx| {
            if element.player_id != player {
                return;
            }
            let Some(calls) = element.player.as_mut().map(|media| media.OnPipelineNotification(notification)) else {
                return;
            };
            element.RunClientCalls(cx, calls);
        });
    }

    // The URL loader clients' messages: each element's loader moves the
    // arrived bytes into its data source; the player then reports whether
    // it still downloads (NotifyDownloading).
    fn PollLoaders(&self) {
        let nodes: Vec<u64> = self.elements.borrow().keys().copied().collect();
        for node in nodes {
            self.With(node, |element, cx| {
                let Some(loader) = element.loader.as_mut() else {
                    return;
                };
                loader.Poll(cx.host(), cx.owner.NetworkWake());
                // WebMediaPlayer::WouldTaintOrigin for drawImage and the
                // LayoutVideo.
                let taint = loader.WouldTaintOrigin();
                element.state.video_would_taint_origin.set(taint);
                if let Some(layout) = &element.layout {
                    layout.would_taint_origin.set(taint);
                }
                let calls = element.player.as_mut().map(|player| player.NotifyDownloading()).unwrap_or_default();
                element.RunClientCalls(cx, calls);
            });
        }
    }

    /// The element's WebAudioSourceProviderImpl (HTMLMediaElement::
    /// GetAudioSourceProvider) for a MediaElementAudioSourceNode; None when
    /// `node` is not a media element of the Window's Document.
    pub fn AudioSourceProvider(&self, node: u64) -> Option<Arc<dyn media::MediaElementAudioSourceProvider>> {
        self.ProcessLifecycle();
        self.With(node, |element, _| element.provider.get_or_init(WebAudioSourceProviderImpl::new).clone() as Arc<dyn media::MediaElementAudioSourceProvider>)
    }

    /// LocalDOMWindow destruction: every element's player stops
    /// (HTMLMediaElement::ContextDestroyed).
    pub fn ContextDestroyed(&self) {
        let nodes: Vec<u64> = self.elements.borrow().keys().copied().collect();
        for node in nodes {
            self.With(node, |element, cx| element.ContextDestroyed(cx));
        }
        self.elements.borrow_mut().clear();
        self.players.borrow_mut().clear();
        self.dispatcher.borrow_mut().take();
        self.settlements.borrow_mut().clear();
        self.video_frame_callback_queue.borrow_mut().clear();
    }

    /// ScriptedAnimationController::ExecuteVideoFrameCallbacks
    /// (scripted_animation_controller.cc:167-176), run in the rendering
    /// steps before the requestAnimationFrame callbacks (page_animator.cc:
    /// 326-337): each queued element's OnExecution with the frame's
    /// DOMHighResTimeStamp `high_res_now_ms` (of `frame_time`). The callbacks
    /// run with no element borrowed, each followed by the microtask
    /// checkpoint; their exceptions are reported
    /// (InvokeAndReportException).
    pub fn ExecuteVideoFrameCallbacks(
        &self,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        high_res_now_ms: f64,
        frame_time: Instant,
        report_error: &mut dyn FnMut(&javascript::javascript_runtime::JavaScriptException),
    ) {
        let queue = std::mem::take(&mut *self.video_frame_callback_queue.borrow_mut());
        for node in queue {
            let execution = {
                let mut elements = self.elements.borrow_mut();
                let Some(element) = elements.get_mut(&node) else {
                    continue;
                };
                element.OnExecution(high_res_now_ms, frame_time)
            };
            let Some((metadata, is_hfr)) = execution else {
                continue;
            };
            if let Some(metadata) = metadata {
                let mut index = 0;
                loop {
                    // VideoFrameRequestCallbackCollection::
                    // ExecuteFrameCallbacks stops when the context is
                    // destroyed; a cancelled callback is skipped.
                    if !realm.IsValid() {
                        break;
                    }
                    let entry = self
                        .elements
                        .borrow_mut()
                        .get_mut(&node)
                        .and_then(|element| element.TakeVideoFrameCallbackToInvoke(index));
                    let Some(callback) = entry else {
                        break;
                    };
                    index += 1;
                    let Some(callback) = callback else {
                        continue;
                    };
                    let result = runtime.Call(
                        realm,
                        &callback,
                        &HostValue::default(),
                        &[HostValue::Number(high_res_now_ms), metadata.clone()],
                    );
                    if let Some(error) = result.exception {
                        report_error(&error);
                    }
                    runtime.PerformMicrotaskCheckpoint();
                    for error in runtime.TakePendingExceptions(realm) {
                        report_error(&error);
                    }
                }
            }
            let cx = self.Cx();
            if let Some(element) = self.elements.borrow_mut().get_mut(&node) {
                element.FinishVideoFrameCallbacks(&cx, is_hfr);
            }
        }
    }

    /// The `__media` native: `arguments[0]` names the member, `arguments[1]`
    /// is the receiver. Returns `[value, settlements]`.
    pub fn Invoke(&self, arguments: &[HostValue]) -> HostResult {
        self.RefreshWake();
        let operation = Text(arguments, 0).unwrap_or_default();
        if operation == "install" {
            if let Some(HostValue::JavaScriptFunction(function)) = arguments.get(1) {
                *self.dispatcher.borrow_mut() = Some(function.clone());
            }
            return NativeResult(HostValue::default(), HostValue::Null(JavaScriptNull));
        }
        if operation == "canPlayType" {
            let kind = Text(arguments, 2).unwrap_or_default();
            return NativeResult(
                HostValue::String(self.host.playback.supports_type(&kind).as_str().into()),
                HostValue::Null(JavaScriptNull),
            );
        }
        self.ProcessLifecycle();
        let Some(node) = Receiver(arguments) else {
            return NativeResult(NativeError("TypeError", "Illegal invocation"), HostValue::Null(JavaScriptNull));
        };
        let rest = &arguments[arguments.len().min(2)..];
        let value = self.With(node, |element, cx| Member(element, cx, &operation, rest));
        let value = value.unwrap_or_else(|| NativeError("TypeError", "Illegal invocation"));
        let settlements = self.TakeSettlementsValue();
        NativeResult(value, settlements)
    }
}

// One member of the receiver.
fn Member(element: &mut MediaElement, cx: &Cx, operation: &str, a: &[HostValue]) -> HostValue {
    let undefined = HostValue::default();
    let number = |index: usize| match a.get(index) {
        Some(HostValue::Number(value)) => *value,
        Some(HostValue::Boolean(flag)) => *flag as u8 as f64,
        _ => f64::NAN,
    };
    let boolean = |index: usize| match a.get(index) {
        Some(HostValue::Boolean(flag)) => *flag,
        Some(HostValue::Number(value)) => *value != 0.0,
        _ => false,
    };
    match operation {
        "networkState" => HostValue::Number(match element.NetworkState() {
            MediaNetworkState::Empty => 0.0,
            MediaNetworkState::Idle => 1.0,
            MediaNetworkState::Loading => 2.0,
            MediaNetworkState::NoSource => 3.0,
        }),
        "readyState" => HostValue::Number(element.ReadyState() as u8 as f64),
        "seeking" => HostValue::Boolean(element.Seeking()),
        "currentTime" => HostValue::Number(element.currentTime(cx)),
        "setCurrentTime" => {
            element.setCurrentTime(cx, number(0));
            undefined
        }
        "duration" => HostValue::Number(element.Duration()),
        "paused" => HostValue::Boolean(element.Paused()),
        "ended" => HostValue::Boolean(element.ended(cx)),
        "currentSrc" => HostValue::String(
            element
                .state
                .current_src
                .borrow()
                .as_ref()
                .map_or_else(String::new, |url| url.to_string()),
        ),
        "error" => element.ErrorValue(),
        "buffered" => RangesValue(&element.BufferedInternal()),
        "seekable" => RangesValue(&element.SeekableInternal()),
        "played" => RangesValue(&element.played(cx)),
        "volume" => HostValue::Number(element.state.volume.get()),
        "setVolume" => match element.setVolume(cx, number(0)) {
            Ok(()) => undefined,
            Err(message) => NativeError("IndexSizeError", &message),
        },
        "muted" => HostValue::Boolean(element.Muted(cx)),
        "setMuted" => {
            element.setMuted(cx, boolean(0));
            undefined
        }
        "playbackRate" => HostValue::Number(element.state.playback_rate.get()),
        "setPlaybackRate" => match element.setPlaybackRate(cx, number(0)) {
            Ok(()) => undefined,
            Err(message) => NativeError("NotSupportedError", &message),
        },
        "defaultPlaybackRate" => HostValue::Number(element.state.default_playback_rate.get()),
        "setDefaultPlaybackRate" => {
            element.setDefaultPlaybackRate(cx, number(0));
            undefined
        }
        "preservesPitch" => HostValue::Boolean(element.preserves_pitch),
        "setPreservesPitch" => {
            element.setPreservesPitch(boolean(0));
            undefined
        }
        "preload" => HostValue::String(
            match element.PreloadType(cx) {
                Preload::None => "none",
                Preload::MetaData => "metadata",
                Preload::Auto => "auto",
            }
            .into(),
        ),
        // HTMLMediaElement::load (:1086-1093).
        "load" => {
            element.state.ignore_preload_none.set(true);
            element.InvokeLoadAlgorithm(cx);
            undefined
        }
        // HTMLMediaElement::playForBindings: the promise's id; a failure
        // rejects it at once with [name, message].
        "play" => {
            let promise = number(0);
            let promise = (promise.is_finite() && promise > 0.0).then_some(promise as u64);
            match element.Play(cx, promise) {
                Some((name, message)) => {
                    HostValue::Array(vec![HostValue::String(name.into()), HostValue::String(message)])
                }
                None => HostValue::Null(JavaScriptNull),
            }
        }
        "pause" => {
            element.pause(cx);
            undefined
        }
        // HTMLMediaElement::SetSrcObjectVariant(null): no media provider
        // object exists, so only null is accepted (by the bootstrap).
        "setSrcObject" => {
            element.InvokeLoadAlgorithm(cx);
            undefined
        }
        "isMedia" => HostValue::Boolean(true),
        // HTMLVideoElement::getVideoPlaybackQuality (html_video_element.cc:
        // 640-660): the player's decoded and dropped frame counts.
        "videoPlaybackQuality" if element.is_video => element.VideoPlaybackQuality(),
        // HTMLVideoElement.requestVideoFrameCallback /
        // cancelVideoFrameCallback (video_frame_callback_requester_impl.cc:
        // 330-353); the bootstrap checks the callback is callable.
        "requestVideoFrameCallback" if element.is_video => match a.first().and_then(CallbackArgument) {
            Some(callback) => HostValue::Number(element.requestVideoFrameCallback(callback) as f64),
            None => NativeError("TypeError", "Failed to execute 'requestVideoFrameCallback' on 'HTMLVideoElement': The callback provided as parameter 1 is not a function."),
        },
        "cancelVideoFrameCallback" if element.is_video => {
            let id = number(0);
            if id.is_finite() && id >= 0.0 {
                element.cancelVideoFrameCallback(id as u64);
            }
            undefined
        }
        _ => NativeError("TypeError", "Illegal invocation"),
    }
}

fn SettlementValue(settlement: &Settlement) -> Vec<HostValue> {
    match settlement {
        Settlement::Resolve(id) => vec![HostValue::String("resolve".into()), HostValue::Number(*id as f64)],
        Settlement::Reject(id, name, message) => vec![
            HostValue::String("reject".into()),
            HostValue::Number(*id as f64),
            HostValue::String((*name).into()),
            HostValue::String(message.clone()),
        ],
    }
}

fn NativeResult(value: HostValue, settlements: HostValue) -> HostResult {
    HostResult {
        value: HostValue::Array(vec![value, settlements]),
        ..Default::default()
    }
}

fn NativeError(name: &str, message: &str) -> HostValue {
    HostValue::Record(vec![
        ("__mediaError".to_owned(), HostValue::String(name.into())),
        ("message".to_owned(), HostValue::String(message.into())),
    ])
}

fn Text(a: &[HostValue], index: usize) -> Option<String> {
    match a.get(index)? {
        HostValue::String(text) => Some(text.clone()),
        HostValue::String16(units) => Some(String::from_utf16_lossy(units)),
        _ => None,
    }
}

// The receiver's node: a wrapper of this Document's namespace.
fn Receiver(a: &[HostValue]) -> Option<u64> {
    match a.get(1)? {
        HostValue::Object(object) => Some(object.id),
        HostValue::Retained(_, inner) => match &**inner {
            HostValue::Object(object) => Some(object.id),
            _ => None,
        },
        _ => None,
    }
}

// A callback argument (V8VideoFrameRequestCallback).
fn CallbackArgument(value: &HostValue) -> Option<JavaScriptFunction> {
    match value {
        HostValue::JavaScriptFunction(function) => Some(function.clone()),
        HostValue::Retained(_, inner) => CallbackArgument(inner),
        _ => None,
    }
}

/// The element id a Web Audio call names (MediaElementAudioSourceOptions.
/// mediaElement), for the facade.
pub fn ElementArgument(value: &HostValue) -> Option<u64> {
    match value {
        HostValue::Object(object) => Some(object.id),
        HostValue::Retained(_, inner) => ElementArgument(inner),
        _ => None,
    }
}
