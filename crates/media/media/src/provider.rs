//! LocalFrameClient::CreateWebMediaPlayer and media::DecoderFactory.
//! A profile selects a provider. A Page binds it to the platform once,
//! and each element load gets its own document-thread WebMediaPlayer.
use crate::{
    AudioDecoderProvider, VideoDecoderSelection, VideoDecoderService, WebMediaPlayer, WebMediaPlayerImpl,
    WebMediaPlayerParams,
};
use std::sync::Arc;

// Kept: Blink WebLocalFrameClient's player factory, impl in media and embedders.
pub trait MediaProvider: Send + Sync {
    /// Resolve the same decoder set for MIME queries, playback and decodeAudioData.
    fn decoders(&self, platform: Option<Arc<dyn VideoDecoderService>>) -> MediaDecoders;
    fn create_player(&self, params: WebMediaPlayerParams, decoders: &MediaDecoders) -> Box<dyn WebMediaPlayer>;
}

#[derive(Clone, Default)]
pub struct MediaDecoders {
    pub audio: Option<Arc<dyn AudioDecoderProvider>>,
    pub video: Option<VideoDecoderSelection>,
}

/// Playback with independently selectable audio and video. A missing
/// service disables that stream, including any platform fallback for it.
pub struct DefaultMediaProvider {
    pub audio: Option<Arc<dyn AudioDecoderProvider>>,
    pub video: Option<Arc<dyn VideoDecoderService>>,
}

impl DefaultMediaProvider {
    fn audio_decoders() -> Arc<dyn AudioDecoderProvider> {
        Arc::new(webaudio::decode::BuiltinAudioDecoders)
    }

    fn video_decoders() -> Arc<dyn VideoDecoderService> {
        Arc::new(crate::dav1d_video_decoder::Dav1dDecoderService)
    }

    pub fn audio_only() -> Self {
        Self {
            audio: Some(Self::audio_decoders()),
            video: None,
        }
    }

    pub fn video_only() -> Self {
        Self {
            audio: None,
            video: Some(Self::video_decoders()),
        }
    }
}

impl Default for DefaultMediaProvider {
    fn default() -> Self {
        Self {
            audio: Some(Self::audio_decoders()),
            video: Some(Self::video_decoders()),
        }
    }
}

impl MediaProvider for DefaultMediaProvider {
    fn decoders(&self, platform: Option<Arc<dyn VideoDecoderService>>) -> MediaDecoders {
        MediaDecoders {
            audio: self.audio.clone(),
            video: self
                .video
                .as_ref()
                .and_then(|software| VideoDecoderSelection::new(platform, Some(software.clone()))),
        }
    }

    fn create_player(&self, params: WebMediaPlayerParams, decoders: &MediaDecoders) -> Box<dyn WebMediaPlayer> {
        Box::new(WebMediaPlayerImpl::new(params, decoders))
    }
}

/// Page-scoped binding. Windows share the selection, never the player.
/// The empty value has no constructor, codecs, demuxer or task runner.
#[derive(Clone, Default)]
pub struct MediaPlayerFactory(Option<Arc<Playback>>);

struct Playback {
    provider: Arc<dyn MediaProvider>,
    decoders: MediaDecoders,
}

impl MediaPlayerFactory {
    pub fn bind(provider: Arc<dyn MediaProvider>, platform: Option<Arc<dyn VideoDecoderService>>) -> Self {
        let decoders = provider.decoders(platform);
        if decoders.video.is_none() && decoders.audio.is_none() {
            return Self::default();
        }
        Self(Some(Arc::new(Playback { provider, decoders })))
    }

    pub fn audio(&self) -> Option<Arc<dyn AudioDecoderProvider>> {
        self.0.as_ref()?.decoders.audio.clone()
    }

    pub fn has_video(&self) -> bool {
        self.0.as_ref().is_some_and(|p| p.decoders.video.is_some())
    }

    pub fn supports_type(&self, content_type: &str) -> crate::mime_util::SupportsType {
        self.0
            .as_ref()
            .map_or(crate::mime_util::SupportsType::NotSupported, |p| {
                crate::mime_util::GetSupportsType(content_type, &p.decoders)
            })
    }

    pub fn can_load(&self, url: &str, content_type: &str) -> bool {
        self.0
            .as_ref()
            .is_some_and(|p| crate::mime_util::CanLoadURL(url, content_type, &p.decoders))
    }

    pub fn create_player(&self, params: WebMediaPlayerParams) -> Option<Box<dyn WebMediaPlayer>> {
        let playback = self.0.as_ref()?;
        if !params.is_video && playback.decoders.audio.is_none() {
            return None;
        }
        Some(playback.provider.create_player(params, &playback.decoders))
    }
}
