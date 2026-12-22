//! HTMLMediaElement and HTMLVideoElement (Blink core/html/media) behind the
//! generated `HTMLMediaElementImpl` / `HTMLVideoElementImpl`: the reflected
//! content attributes. The playback members (networkState, readyState,
//! currentTime, duration, paused, ended, play / pause / load, canPlayType,
//! volume, muted, the rates, buffered / seekable / played, error,
//! srcObject, preload) run the element's media algorithms in
//! `html_media_element` through the Window bootstrap's `media_element.js`.
//! videoWidth / videoHeight read the player's natural size from the layout
//! facts the element's player publishes (else the first frame the DOM
//! owner retains for the element).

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

impl HTMLElementBinding<'_> {
    // HTMLVideoElement::videoWidth / videoHeight (html_video_element.cc:
    // 345-357): the player's natural size (WebMediaPlayer::NaturalSize,
    // known from the metadata on); without a player, the frame the DOM
    // owner retains for the element (the platform first-frame decode).
    fn VideoNaturalSize(&self) -> (u32, u32) {
        let player = self
            .document
            .VideoLayoutStateForElement(self.index)
            .and_then(|state| state.player_natural_size)
            .filter(|size| !size.IsEmpty());
        if let Some(size) = player {
            return (size.width() as u32, size.height() as u32);
        }
        self.document
            .VideoFrameMetadataFor(self.receiver)
            .map_or((0, 0), |frame| (frame.width, frame.height))
    }
}

impl HTMLVideoElementImpl for HTMLElementBinding<'_> {
    fn videoWidth(&self) -> IDLResult<u32> {
        Ok(self.VideoNaturalSize().0)
    }
    fn videoHeight(&self) -> IDLResult<u32> {
        Ok(self.VideoNaturalSize().1)
    }
}
