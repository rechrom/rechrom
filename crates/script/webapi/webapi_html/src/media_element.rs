//! HTMLMediaElement and HTMLVideoElement (Blink core/html/media) behind the
//! generated `HTMLMediaElementImpl` / `HTMLVideoElementImpl`: the reflected
//! content attributes. The playback members (networkState, readyState,
//! currentTime, duration, paused, ended, play / pause / load, canPlayType,
//! volume, muted, the rates, buffered / seekable / played, error,
//! srcObject, preload) run the element's media algorithms in
//! `html_media_element` through the Window bootstrap's `media_element.js`.
//! videoWidth / videoHeight read the frame the DOM owner retains for the
//! element (the poster or first frame; video playback is the next round's
//! VideoRenderer).

use webapi_bindings::idl::{DOMString, IDLResult};

use crate::bindings::HTMLElementBinding;
use crate::idl::{HTMLMediaElementImpl, HTMLVideoElementImpl};

impl HTMLMediaElementImpl for HTMLElementBinding<'_> {
    fn crossOrigin(&self) -> IDLResult<Option<DOMString>> {
        self.CrossOrigin()
    }
    fn setCrossOrigin(&mut self, value: Option<DOMString>) -> IDLResult<()> {
        self.SetReflectNullable("crossorigin", value)
    }
}

impl HTMLVideoElementImpl for HTMLElementBinding<'_> {
    // HTMLVideoElement::videoWidth / videoHeight: the natural size of the
    // current frame (0 without one).
    fn videoWidth(&self) -> IDLResult<u32> {
        Ok(self
            .document
            .VideoFrameMetadataFor(self.receiver)
            .map_or(0, |frame| frame.width))
    }
    fn videoHeight(&self) -> IDLResult<u32> {
        Ok(self
            .document
            .VideoFrameMetadataFor(self.receiver)
            .map_or(0, |frame| frame.height))
    }
}
