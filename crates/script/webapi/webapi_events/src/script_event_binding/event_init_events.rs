//! ProgressEvent, MediaQueryListEvent, PageTransitionEvent and
//! HashChangeEvent behind their generated `<Name>Impl` traits
//! (idl/progress_event.idl, media_query_list_event.idl,
//! page_transition_event.idl, hash_change_event.idl and their `*Init`
//! dictionaries). Each is a plain-valued Event subclass: the constructor
//! builds the translated Blink Event of that interface from its init
//! dictionary (`Event(type, initializer)`, the realm's Event clock) and
//! every attribute reads that Event (`EventRef::Typed`). No member needs a
//! script value or the script invocation; PopStateEvent and ErrorEvent
//! (script-valued state / error) are the fetch area's
//! (`webapi_fetch::navigation::events`).
//!
//! The trusted forms are created where Blink creates them, by the
//! dispatchers the facade owns: [`CreateProgressEvent`] for
//! XMLHttpRequest's progress events (XMLHttpRequestProgressEventThrottle /
//! xml_http_request.cc DispatchProgressEvent) and
//! [`CreateMediaQueryListEvent`] for MediaQueryList's `change`
//! (MediaQueryMatcher::MediaFeaturesChanged -> MediaQueryListEvent(list)).

use interaction::events::{
    AnimationEvent, AnimationPlaybackEvent, EventClock, EventInit as NativeEventInit, EventRef,
    HashChangeEvent, MediaQueryListEvent, PageTransitionEvent, ProgressEvent,
    ProgressEventInit as NativeProgressEventInit, ToggleEvent, TransitionEvent,
};
use javascript::javascript_runtime::HostObjectRef;
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

use super::ScriptEventBinding;
use crate::bindings::EventBindingHost;
use crate::idl;
use crate::script_event::{BindScriptEvent, WithEventClock};

/// The trusted ProgressEvent of `event_type` (progress_event.cc:42-49:
/// Bubbles::kNo, Cancelable::kNo), as XMLHttpRequest dispatches it.
pub fn CreateProgressEvent(
    clock: &dyn EventClock,
    event_type: &str,
    length_computable: bool,
    loaded: f64,
    total: f64,
) -> EventRef {
    let mut event = ProgressEvent::Create(event_type, length_computable, loaded, total, clock);
    event.BaseEventMut().SetTrusted(true);
    EventRef::new(event)
}

/// The trusted `change` MediaQueryListEvent of a MediaQueryList whose
/// result changed (media_query_list_event.h:24-27), carrying the list's
/// media text and its new matches value.
pub fn CreateMediaQueryListEvent(clock: &dyn EventClock, media: String, matches: bool) -> EventRef {
    let mut event = MediaQueryListEvent::Create(media, matches, clock);
    event.BaseEventMut().SetTrusted(true);
    EventRef::new(event)
}

/// The trusted AnimationPlaybackEvent of an Animation's `finish` / `cancel`
/// (Animation::QueueFinishedEvent / Animation::cancel, animation.cc:
/// 3331-3340, 3388-3434; animation_playback_event.cc:14-19).
pub fn CreateAnimationPlaybackEvent(
    clock: &dyn EventClock,
    event_type: &str,
    current_time: Option<f64>,
    timeline_time: Option<f64>,
) -> EventRef {
    let mut event = AnimationPlaybackEvent::Create(event_type, current_time, timeline_time, clock);
    event.BaseEventMut().SetTrusted(true);
    EventRef::new(event)
}

use interaction::events::EventInterface as _;

// cpp: third_party/blink/renderer/core/events/animation_playback_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::AnimationPlaybackEventImpl for ScriptEventBinding<'_, H> {
    fn currentTime(&self) -> IDLResult<Option<f64>> {
        self.Typed(AnimationPlaybackEvent::currentTime)
    }
    fn timelineTime(&self) -> IDLResult<Option<f64>> {
        self.Typed(AnimationPlaybackEvent::timelineTime)
    }
    // animation_playback_event.cc:21-26.
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::AnimationPlaybackEventInit,
    ) -> IDLResult<HostObjectRef> {
        let event_init = EventInit(init.bubbles, init.cancelable, init.composed);
        let (current_time, timeline_time) = (init.currentTime, init.timelineTime);
        let event = WithEventClock(&*self.host, |clock| {
            AnimationPlaybackEvent::WithInitializer(
                kind.ToText(),
                &event_init,
                current_time,
                timeline_time,
                clock,
            )
        });
        Ok(self.BindConstructed(EventRef::new(event)))
    }
}

impl<H: EventBindingHost + ?Sized> ScriptEventBinding<'_, H> {
    /// The receiver's translated Event as Blink subclass `T` (the
    /// generated receiver check already selected the interface, so a miss
    /// declines).
    fn Typed<T: interaction::events::EventInterface + 'static, R>(
        &self,
        read: impl FnOnce(&T) -> R,
    ) -> IDLResult<R> {
        let native = self.Native()?;
        let typed = native.Typed::<T>().ok_or(IDLException::NotImplemented)?;
        let owner = typed.borrow();
        Ok(read(&*owner))
    }

    /// Binds a script-constructed Event subclass (no view, no
    /// capabilities).
    fn BindConstructed(&mut self, event: EventRef) -> HostObjectRef {
        BindScriptEvent(&mut *self.host, event, None)
    }
}

fn EventInit(bubbles: bool, cancelable: bool, composed: bool) -> NativeEventInit {
    NativeEventInit {
        bubbles,
        cancelable,
        composed,
    }
}

// cpp: third_party/blink/renderer/core/events/progress_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::ProgressEventImpl for ScriptEventBinding<'_, H> {
    fn lengthComputable(&self) -> IDLResult<bool> {
        self.Typed(ProgressEvent::lengthComputable)
    }
    fn loaded(&self) -> IDLResult<f64> {
        self.Typed(ProgressEvent::loaded)
    }
    fn total(&self) -> IDLResult<f64> {
        self.Typed(ProgressEvent::total)
    }
    // progress_event.h:43-46 Create(type, initializer) ->
    // progress_event.cc:35-40.
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::ProgressEventInit,
    ) -> IDLResult<HostObjectRef> {
        let event_init = EventInit(init.bubbles, init.cancelable, init.composed);
        let progress = NativeProgressEventInit {
            length_computable: init.lengthComputable,
            loaded: init.loaded,
            total: init.total,
        };
        let event = WithEventClock(&*self.host, |clock| {
            ProgressEvent::WithInitializer(kind.ToText(), &event_init, progress, clock)
        });
        Ok(self.BindConstructed(EventRef::new(event)))
    }
}

// cpp: third_party/blink/renderer/core/css/media_query_list_event.h
impl<H: EventBindingHost + ?Sized> idl::MediaQueryListEventImpl for ScriptEventBinding<'_, H> {
    fn media(&self) -> IDLResult<DOMString> {
        self.Typed(|event: &MediaQueryListEvent| DOMString::Text(event.media().into()))
    }
    fn matches(&self) -> IDLResult<bool> {
        self.Typed(MediaQueryListEvent::matches)
    }
    // media_query_list_event.h:29-39 (both members have IDL defaults, so
    // hasMedia() / hasMatches() always hold after the dictionary
    // conversion).
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::MediaQueryListEventInit,
    ) -> IDLResult<HostObjectRef> {
        let event_init = EventInit(init.bubbles, init.cancelable, init.composed);
        let media = init.media.ToText();
        let matches = init.matches;
        let event = WithEventClock(&*self.host, |clock| {
            MediaQueryListEvent::WithInitializer(
                kind.ToText(),
                &event_init,
                Some(media),
                Some(matches),
                clock,
            )
        });
        Ok(self.BindConstructed(EventRef::new(event)))
    }
}

// cpp: third_party/blink/renderer/core/events/page_transition_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::PageTransitionEventImpl for ScriptEventBinding<'_, H> {
    fn persisted(&self) -> IDLResult<bool> {
        let native = self.Native()?;
        let owner = native.borrow();
        owner
            .AsPageTransitionEvent()
            .map(PageTransitionEvent::persisted)
            .ok_or(IDLException::NotImplemented)
    }
    // page_transition_event.cc:43-49 PageTransitionEvent(type, initializer):
    // persisted_ is initializer->persisted() (false when absent).
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::PageTransitionEventInit,
    ) -> IDLResult<HostObjectRef> {
        let event_init = EventInit(init.bubbles, init.cancelable, init.composed);
        let persisted = init.persisted.unwrap_or(false);
        let event = WithEventClock(&*self.host, |clock| {
            PageTransitionEvent::WithInitializer(&kind.ToText(), &event_init, persisted, clock)
        });
        Ok(self.BindConstructed(EventRef::new(event)))
    }
}

// cpp: third_party/blink/renderer/core/events/toggle_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::ToggleEventImpl for ScriptEventBinding<'_, H> {
    // toggle_event.h oldState().
    fn oldState(&self) -> IDLResult<DOMString> {
        self.Typed(|event: &ToggleEvent| DOMString::Text(event.oldState().into()))
    }
    // toggle_event.h newState().
    fn newState(&self) -> IDLResult<DOMString> {
        self.Typed(|event: &ToggleEvent| DOMString::Text(event.newState().into()))
    }
    // toggle_event.cc:42-56 ToggleEvent(type, ToggleEventInit): both states
    // default to "" in the dictionary; `source` becomes the source Element.
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::ToggleEventInit,
    ) -> IDLResult<HostObjectRef> {
        let event_init = EventInit(init.bubbles, init.cancelable, init.composed);
        let old_state = init.oldState.ToText();
        let new_state = init.newState.ToText();
        let source_value = init.source.map(javascript::javascript_runtime::HostValue::Object);
        let source = crate::script_event::ScriptEventTarget(&*self.host, source_value.as_ref());
        let event = WithEventClock(&*self.host, |clock| {
            ToggleEvent::WithInitializer(
                &kind.ToText(),
                &event_init,
                &old_state,
                &new_state,
                source,
                foundation::RuntimeEnabledFeatures::ShadowRootReferenceTargetEnabled(),
                clock,
            )
        });
        Ok(self.BindConstructed(EventRef::new(event)))
    }
}

// cpp: third_party/blink/renderer/core/events/transition_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::TransitionEventImpl for ScriptEventBinding<'_, H> {
    fn propertyName(&self) -> IDLResult<DOMString> {
        self.Typed(|event: &TransitionEvent| DOMString::Text(event.propertyName().into()))
    }
    fn elapsedTime(&self) -> IDLResult<f64> {
        self.Typed(TransitionEvent::elapsedTime)
    }
    fn pseudoElement(&self) -> IDLResult<DOMString> {
        self.Typed(|event: &TransitionEvent| DOMString::Text(event.pseudoElement().into()))
    }
    // transition_event.cc:47-54 TransitionEvent(type, initializer): every
    // member has an IDL default.
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::TransitionEventInit,
    ) -> IDLResult<HostObjectRef> {
        let event_init = EventInit(init.bubbles, init.cancelable, init.composed);
        let property_name = init.propertyName.ToText();
        let elapsed_time = init.elapsedTime;
        let pseudo_element = init.pseudoElement.ToText();
        let event = WithEventClock(&*self.host, |clock| {
            TransitionEvent::WithInitializer(
                kind.ToText(),
                &event_init,
                property_name,
                elapsed_time,
                pseudo_element,
                clock,
            )
        });
        Ok(self.BindConstructed(EventRef::new(event)))
    }
}

// cpp: third_party/blink/renderer/core/events/animation_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::AnimationEventImpl for ScriptEventBinding<'_, H> {
    fn animationName(&self) -> IDLResult<DOMString> {
        self.Typed(|event: &AnimationEvent| DOMString::Text(event.animationName().into()))
    }
    fn elapsedTime(&self) -> IDLResult<f64> {
        self.Typed(AnimationEvent::elapsedTime)
    }
    fn pseudoElement(&self) -> IDLResult<DOMString> {
        self.Typed(|event: &AnimationEvent| DOMString::Text(event.pseudoElement().into()))
    }
    // animation_event.cc:36-44 AnimationEvent(type, initializer): every
    // member has an IDL default.
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::AnimationEventInit,
    ) -> IDLResult<HostObjectRef> {
        let event_init = EventInit(init.bubbles, init.cancelable, init.composed);
        let animation_name = init.animationName.ToText();
        let elapsed_time = init.elapsedTime;
        let pseudo_element = init.pseudoElement.ToText();
        let event = WithEventClock(&*self.host, |clock| {
            AnimationEvent::WithInitializer(
                kind.ToText(),
                &event_init,
                animation_name,
                elapsed_time,
                pseudo_element,
                clock,
            )
        });
        Ok(self.BindConstructed(EventRef::new(event)))
    }
}

// cpp: third_party/blink/renderer/core/events/hash_change_event.h
impl<H: EventBindingHost + ?Sized> idl::HashChangeEventImpl for ScriptEventBinding<'_, H> {
    fn oldURL(&self) -> IDLResult<DOMString> {
        self.Typed(|event: &HashChangeEvent| DOMString::Text(event.oldURL().into()))
    }
    fn newURL(&self) -> IDLResult<DOMString> {
        self.Typed(|event: &HashChangeEvent| DOMString::Text(event.newURL().into()))
    }
    // hash_change_event.h:63-70
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::HashChangeEventInit,
    ) -> IDLResult<HostObjectRef> {
        let event_init = EventInit(init.bubbles, init.cancelable, init.composed);
        let old_url = init.oldURL.map(|url| url.ToText());
        let new_url = init.newURL.map(|url| url.ToText());
        let event = WithEventClock(&*self.host, |clock| {
            HashChangeEvent::WithInitializer(kind.ToText(), &event_init, old_url, new_url, clock)
        });
        Ok(self.BindConstructed(EventRef::new(event)))
    }
}
