//! HTMLMediaElement's playback algorithms and the Window's media task source.
//! Reflected element attributes, including video.poster, stay in HTML.
use super::*;
use crate::{features::WindowNative, realm_global::WindowJavaScriptBindings};
use webapi_html::html_media_element::{BOOTSTRAP_SOURCE, MEDIA_NATIVE};

pub struct HTMLMedia;

impl HTMLMedia {
    pub const AVAILABLE: bool = foundation::WEB_MODULES.api.html_media;

    pub fn installed(features: &WebApiFeatures) -> bool {
        Self::AVAILABLE && features.modules().natives.iter().any(|n| n.name == MEDIA_NATIVE)
    }
}

impl WebApiFeature for HTMLMedia {
    fn install(self, registry: &mut WebApiRegistry) {
        assert!(Self::AVAILABLE, "HTMLMedia is disabled in this build");
        registry.bindings(
            webapi_html::idl::HTML_MEDIA_INTERFACES,
            webapi_html::idl::HTML_MEDIA_BOOTSTRAP_SOURCE,
        );
        registry.bindings(&[], webapi_html::idl::HTML_MEDIA_MEMBERS_BOOTSTRAP_SOURCE);
        registry.native(MEDIA_NATIVE, BOOTSTRAP_SOURCE, |_| Box::new(HTMLMedia));
    }
}

impl WindowNative for HTMLMedia {
    fn prepare(
        &self,
        window: &WindowJavaScriptBindings,
        arguments: &[HostValue],
    ) -> HostContinuation {
        let media = window.MediaElements();
        let arguments = arguments.to_vec();
        Box::new(move |_| match media {
            Some(media) => media.Invoke(&arguments),
            None => HostResult::default(),
        })
    }
}
