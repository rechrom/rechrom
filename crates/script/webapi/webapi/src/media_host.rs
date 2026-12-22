#![allow(non_snake_case)]

//! The Window's media elements (`webapi_html::html_media_element`) joined
//! to the pieces only the facade holds: the current Document's bindings
//! (the Document, the EventDispatcher an element's events go through, the
//! frame's user activation), the Window's task runner (the media element
//! event task source and its timers) and the Window's URL loader (the media
//! resource loads). Blink's HTMLMediaElement reaches the same through its
//! Document, LocalFrame and ExecutionContext.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use webapi_html::html_media_element::{MediaElementHost, MediaTask, UserActivation, WindowMediaElements};
use webapi_window::task_queue::WindowTaskQueue;

use crate::dom_bindings::DOMJavaScriptBindings;
use webapi_fetch::xml_http_request::XMLHttpRequestLoader;

/// The Document bindings the Window's media elements currently serve
/// (rebound when a new Document reuses the Window).
#[derive(Default)]
pub(crate) struct MediaDocumentSlot(RefCell<Weak<RefCell<DOMJavaScriptBindings>>>);

impl MediaDocumentSlot {
    pub(crate) fn Bind(&self, dom: &Rc<RefCell<DOMJavaScriptBindings>>) {
        *self.0.borrow_mut() = Rc::downgrade(dom);
    }
    fn Get(&self) -> Option<Rc<RefCell<DOMJavaScriptBindings>>> {
        self.0.borrow().upgrade()
    }
}

/// The Window's media elements and their Document slot.
pub(crate) fn CreateWindowMedia(
    tasks: WindowTaskQueue,
    xhr: Rc<RefCell<XMLHttpRequestLoader>>,
    devices: Option<Arc<dyn webaudio::platform::AudioDeviceFactory>>,
    video_decoders: Option<Arc<dyn media::VideoDecoderService>>,
    present_video_frame: Option<webapi_html::doors::PresentVideoFrame>,
    video_frame_callbacks: Rc<webapi_window::scripted_animation::VideoFrameCallbackScheduling>,
    dom: &Rc<RefCell<DOMJavaScriptBindings>>,
) -> (Rc<WindowMediaElements>, Rc<MediaDocumentSlot>) {
    let slot = Rc::new(MediaDocumentSlot::default());
    slot.Bind(dom);
    let document = {
        let slot = slot.clone();
        Rc::new(move || {
            let dom = slot.Get()?;
            let bindings = dom.try_borrow().ok()?;
            Some(bindings.DocumentOwner())
        }) as Rc<dyn Fn() -> Option<Rc<RefCell<dom::DOM>>>>
    };
    let post = {
        let tasks = tasks.clone();
        Rc::new(move |task: MediaTask| tasks.EnqueueTaskWithRuntime(task, None)) as Rc<dyn Fn(MediaTask)>
    };
    let post_delayed = {
        let tasks = tasks.clone();
        Rc::new(move |delay: std::time::Duration, task: Box<dyn FnOnce()>| tasks.EnqueueDelayedNativeTask(delay, task))
            as Rc<dyn Fn(std::time::Duration, Box<dyn FnOnce()>) -> u64>
    };
    let cancel_delayed = {
        let tasks = tasks.clone();
        Rc::new(move |id: u64| tasks.CancelNativeTask(id)) as Rc<dyn Fn(u64)>
    };
    let dispatch_event = {
        let slot = slot.clone();
        Rc::new(
            move |node: u64,
                  name: &'static str,
                  runtime: &mut dyn javascript::javascript_runtime::JavaScriptRuntime,
                  realm: &javascript::javascript_runtime::JavaScriptRealm| {
                let Some(dom) = slot.Get() else {
                    return;
                };
                let event = {
                    let Ok(bindings) = dom.try_borrow() else {
                        return;
                    };
                    bindings.CreateMediaElementEvent(name)
                };
                let _ = DOMJavaScriptBindings::DispatchNativeDOMEvent(&dom, event, node, runtime, realm);
            },
        )
            as Rc<
                dyn Fn(
                    u64,
                    &'static str,
                    &mut dyn javascript::javascript_runtime::JavaScriptRuntime,
                    &javascript::javascript_runtime::JavaScriptRealm,
                ),
            >
    };
    let start_stream = {
        let xhr = xhr.clone();
        Rc::new(move |request: &loader::fetch::xhr_transport::XMLHttpRequestData| {
            match xhr.try_borrow_mut() {
                Ok(mut xhr) => xhr.StartStream(request),
                Err(_) => Err(std::io::Error::other("the Window's loader is busy")),
            }
        })
            as Rc<
                dyn Fn(
                    &loader::fetch::xhr_transport::XMLHttpRequestData,
                ) -> std::io::Result<Box<dyn loader::fetch::xhr_transport::XMLHttpStreamOperation>>,
            >
    };
    let start_request = {
        let xhr = xhr.clone();
        Rc::new(move |request: &loader::fetch::xhr_transport::XMLHttpRequestData| {
            match xhr.try_borrow_mut() {
                Ok(mut xhr) => xhr.StartOperation(request),
                Err(_) => Err(std::io::Error::other("the Window's loader is busy")),
            }
        })
            as Rc<
                dyn Fn(
                    &loader::fetch::xhr_transport::XMLHttpRequestData,
                ) -> std::io::Result<Box<dyn loader::fetch::xhr_transport::XMLHttpRequestOperation>>,
            >
    };
    let user_activation = {
        let slot = slot.clone();
        Rc::new(move || {
            slot.Get()
                .and_then(|dom| dom.try_borrow().ok().map(|bindings| bindings.MediaUserActivation()))
                .unwrap_or_default()
        }) as Rc<dyn Fn() -> UserActivation>
    };
    let document_wake = {
        let xhr = xhr.clone();
        Rc::new(move || xhr.try_borrow().ok().and_then(|xhr| xhr.DocumentWake()))
            as Rc<dyn Fn() -> Option<Arc<dyn Fn() + Send + Sync>>>
    };
    let devices = devices.unwrap_or_else(|| Arc::new(webaudio::platform::NullAudioDeviceFactory));
    // The platform decoders first, then the software ones (DecoderSelector).
    let video_decoders = media::VideoDecoderSelection::new(
        video_decoders.unwrap_or_else(|| Arc::new(media::NullVideoDecoderService)),
    );
    let present_video_frame = present_video_frame
        .unwrap_or_else(|| Rc::new(|_: webapi_html::doors::VideoFramePresentation| {}) as webapi_html::doors::PresentVideoFrame);
    // The element's ScheduleWindowRaf on the Window's
    // ScriptedAnimationController.
    let schedule_video_frame_callbacks =
        Rc::new(move || video_frame_callbacks.ScheduleVideoFrameCallbacksExecution()) as Rc<dyn Fn()>;
    let media = WindowMediaElements::new(MediaElementHost {
        video_decoders,
        present_video_frame,
        schedule_video_frame_callbacks,
        document,
        post,
        post_delayed,
        cancel_delayed,
        dispatch_event,
        start_stream,
        start_request,
        user_activation,
        document_wake,
        devices,
    });
    (media, slot)
}
