//! The Web Audio render thread posts notifications to this Window's task queue.
use super::*;
use crate::{
    features::WindowNative,
    realm_global::{WindowJavaScriptBindings, WindowTaskQueue},
};
use webapi_webaudio::{WindowWebAudio, BOOTSTRAP_SOURCE, WEB_AUDIO_NATIVE};

pub struct WebAudio;
impl WebApiFeature for WebAudio {
    fn install(self, registry: &mut WebApiRegistry) {
        registry.native(WEB_AUDIO_NATIVE, BOOTSTRAP_SOURCE, create);
    }
}

struct Audio {
    audio: Rc<WindowWebAudio>,
    tasks: WindowTaskQueue,
    source: u64,
}

fn create(window: &WindowJavaScriptBindings) -> Box<dyn WindowNative> {
    let audio = webapi_webaudio::WindowWebAudio::new(window.AudioDevices(), window.AudioDecoder());
    let tasks = window.TaskRunner();
    let has_posted = {
        let audio = Rc::downgrade(&audio);
        Rc::new(move || {
            audio
                .upgrade()
                .is_some_and(|audio| audio.HasPostedNotifications())
        }) as Rc<dyn Fn() -> bool>
    };
    // The poster holds the task runner; the queue's source holds the
    // audio state only weakly, so no reference cycle runs through the
    // task queue.
    let poster = {
        let audio = Rc::downgrade(&audio);
        let tasks = tasks.clone();
        Rc::new(move |notification: webaudio::Notification| {
            let audio = audio.clone();
            tasks.EnqueueTaskWithRuntime(
                Box::new(move |runtime, realm| {
                    let Some(audio) = audio.upgrade() else {
                        return;
                    };
                    let Some((dispatcher, calls)) = audio.RunNotification(notification) else {
                        return;
                    };
                    for arguments in calls {
                        let _ = runtime.Call(realm, &dispatcher, &HostValue::default(), &arguments);
                    }
                }),
                None,
            );
        }) as Rc<dyn Fn(webaudio::Notification)>
    };
    audio.SetPoster(poster);
    // createMediaElementSource's element: the Window's media elements'
    // providers (HTMLMediaElement::GetAudioSourceProvider).
    if let Some(media) = window.MediaElements() {
        let media = Rc::downgrade(&media);
        audio.SetMediaElementSourceResolver(Rc::new(move |value: &HostValue| {
            let node = webapi_html::html_media_element::ElementArgument(value)?;
            media.upgrade()?.AudioSourceProvider(node)
        }));
    }
    let take = {
        let audio = Rc::downgrade(&audio);
        Rc::new(move || {
            if let Some(audio) = audio.upgrade() {
                audio.PostTakenNotifications();
            }
        }) as Rc<dyn Fn()>
    };
    let source = tasks.RegisterCrossThreadSource(has_posted, take);
    Box::new(Audio {
        audio,
        tasks,
        source,
    })
}

impl WindowNative for Audio {
    fn prepare(
        &self,
        window: &WindowJavaScriptBindings,
        arguments: &[HostValue],
    ) -> HostContinuation {
        let audio = self.audio.clone();
        audio.SetWake(window.DocumentWake());
        let arguments = arguments.to_vec();
        Box::new(move |_| audio.Invoke(&arguments))
    }
}
impl Drop for Audio {
    fn drop(&mut self) {
        self.tasks.UnregisterCrossThreadSource(self.source);
        self.audio.ContextDestroyed();
    }
}
