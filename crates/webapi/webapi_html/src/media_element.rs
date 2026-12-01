//! HTMLMediaElement and HTMLVideoElement (Blink core/html/media) behind the
//! generated `HTMLMediaElementImpl` / `HTMLVideoElementImpl`. Rechrom has
//! no media pipeline: an element never selects a resource, so its network
//! and ready states stay NETWORK_EMPTY / HAVE_NOTHING, its duration NaN and
//! canPlayType answers "" for every type (no supported MIME type; the
//! site's own fallback runs). videoWidth / videoHeight read the frame the
//! DOM owner retains for the element. Without a resource the element stays
//! paused: play() rejects with Blink's NotSupportedError (the
//! MEDIA_ERR_SRC_NOT_SUPPORTED branch of HTMLMediaElement::Play) and pause()
//! changes nothing.

use javascript::javascript_runtime::HostValue;
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

use crate::bindings::HTMLElementBinding;
use crate::idl::{HTMLMediaElementImpl, HTMLVideoElementImpl};

#[allow(unused_variables)]
impl HTMLMediaElementImpl for HTMLElementBinding<'_> {
    // HTMLMediaElement::currentSrc: the selected resource's URL (none).
    fn currentSrc(&self) -> IDLResult<DOMString> {
        Ok(DOMString::default())
    }
    fn crossOrigin(&self) -> IDLResult<Option<DOMString>> {
        self.CrossOrigin()
    }
    fn setCrossOrigin(&mut self, value: Option<DOMString>) -> IDLResult<()> {
        self.SetReflectNullable("crossorigin", value)
    }
    // HTMLMediaElement::getNetworkState: NETWORK_EMPTY.
    fn getNetworkState(&self) -> IDLResult<u16> {
        Ok(0)
    }
    // HTMLMediaElement::load: the resource selection algorithm, which finds
    // no resource Rechrom can play.
    fn load(&mut self) -> IDLResult<()> {
        Ok(())
    }
    // HTMLMediaElement::canPlayType: "" (no supported type).
    fn canPlayType(&mut self, r#type: DOMString) -> IDLResult<DOMString> {
        Ok(DOMString::default())
    }
    // HTMLMediaElement::getReadyState: HAVE_NOTHING.
    fn getReadyState(&self) -> IDLResult<u16> {
        Ok(0)
    }
    fn seeking(&self) -> IDLResult<bool> {
        Ok(false)
    }
    // HTMLMediaElement::duration: NaN without media.
    fn duration(&self) -> IDLResult<f64> {
        Ok(f64::NAN)
    }
    fn ended(&self) -> IDLResult<bool> {
        Ok(false)
    }
    // HTMLMediaElement::paused (html_media_element.cc:2915-2917): an
    // element that never plays stays paused.
    fn paused(&self) -> IDLResult<bool> {
        Ok(true)
    }
    // HTMLMediaElement::playForBindings / Play (html_media_element.cc:
    // 3139-3200): resource selection found no supported source, so the
    // promise is rejected with NotSupportedError (GetPlayErrorMessage).
    fn playForBindings(&mut self) -> IDLResult<HostValue> {
        Err(IDLException::DOM(
            "NotSupportedError",
            "The element has no supported sources.",
        ))
    }
    // HTMLMediaElement::pause (html_media_element.cc:3256-3260): already
    // paused, so PauseInternal fires no event.
    fn pause(&mut self) -> IDLResult<()> {
        Ok(())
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
