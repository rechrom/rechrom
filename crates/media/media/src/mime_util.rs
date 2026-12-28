//! Media MIME type support: media::internal::MimeUtil (media/base/
//! mime_util_internal.cc at 6c1d401f) behind Blink's MIMETypeRegistry::
//! SupportsMediaMIMEType, with ContentType's lenient parsing
//! (third_party/blink/renderer/platform/network/mime/content_type.cc) and
//! HTMLMediaElement's GetSupportsType / CanLoadURL (core/html/media/
//! html_media_element.cc:293-323, 382-404).
//!
//! The container table is Chrome's desktop build (USE_PROPRIETARY_CODECS,
//! no platform AC-3 / E-AC-3 / DTS / AC-4 / MPEG-H / IAMF decoders). Codec
//! support follows what this engine decodes (media::IsDecoderSupportedAudioType
//! for Symphonia's and the Opus decoders): PCM, MP3, AAC, Vorbis, Opus and
//! FLAC; video codec support is the decoders' (`VideoCodecSupport`: the
//! embedder's platform decoders and the software AV1 decoder), as
//! media::IsSupportedVideoType asks the platform. Deviations: the video
//! codec strings' profiles and levels are not parsed (a known codec prefix
//! with any profile counts as that codec), Theora and Dolby Vision are
//! never supported, and the HLS MIME types are not registered (no HLS
//! demuxer).

use crate::{AudioCodec, MediaDecoders, VideoCodec};

/// MIMETypeRegistry::SupportsType / media::SupportsType.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupportsType {
    NotSupported,
    MaybeSupported,
    Supported,
}

/// MimeUtil::Codec.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Codec {
    Invalid,
    Pcm,
    Mp3,
    Ac3,
    Eac3,
    Mpeg2Aac,
    Mpeg4Aac,
    Mpeg4XheAac,
    Vorbis,
    Opus,
    Flac,
    Dts,
    Dtse,
    DtsXp2,
    Ac4,
    H264,
    Hevc,
    Vp8,
    Vp9,
    Av1,
    Theora,
    /// Dolby Vision, which no decoder here handles.
    OtherVideo,
}

const AAC: &[Codec] = &[Codec::Mpeg2Aac, Codec::Mpeg4Aac, Codec::Mpeg4XheAac];

// MimeUtil::AddSupportedMediaFormats (mime_util_internal.cc:297-445): the
// container's codec set; an empty set implies the codec
// (GetDefaultCodec).
fn ContainerCodecs(mime_type: &str) -> Option<Vec<Codec>> {
    use Codec::*;
    let mp4_audio = [Flac, Mp3, Opus].iter().chain(AAC).copied().collect::<Vec<_>>();
    let mkv_audio = [Pcm, Flac, Mp3, Opus, Vorbis].iter().chain(AAC).copied().collect::<Vec<_>>();
    Some(match mime_type {
        "audio/wav" | "audio/x-wav" => vec![Pcm],
        "audio/webm" => vec![Opus, Vorbis],
        "video/webm" => vec![Opus, Vorbis, Vp8, Vp9, Av1],
        "audio/ogg" => vec![Flac, Opus, Vorbis],
        "video/ogg" | "application/ogg" => vec![Flac, Opus, Vorbis, Theora, Vp8],
        "audio/flac" | "audio/mp3" | "audio/x-mp3" | "audio/aac" => Vec::new(),
        "audio/mpeg" => vec![Mp3],
        "audio/mp4" => mp4_audio,
        "video/mp4" => {
            let mut codecs = mp4_audio;
            codecs.extend([H264, Hevc, Vp9, Av1, OtherVideo]);
            codecs
        }
        "audio/matroska" | "audio/x-matroska" => mkv_audio,
        "video/matroska" | "video/x-matroska" => {
            let mut codecs = mkv_audio;
            codecs.extend([H264, Hevc, Vp8, Vp9, Av1]);
            codecs
        }
        "audio/x-m4a" => AAC.to_vec(),
        "video/x-m4v" | "video/3gpp" => {
            let mut codecs = AAC.to_vec();
            codecs.push(H264);
            codecs
        }
        _ => return None,
    })
}

// MimeUtil::GetDefaultCodec (mime_util_internal.cc:988-1010).
fn DefaultCodec(mime_type: &str) -> Option<Codec> {
    match mime_type {
        "audio/mpeg" | "audio/mp3" | "audio/x-mp3" => Some(Codec::Mp3),
        "audio/aac" => Some(Codec::Mpeg4Aac),
        "audio/flac" => Some(Codec::Flac),
        _ => None,
    }
}

// GetStringToCodecMap (mime_util_internal.cc:39-110).
fn StringToCodec(codec_id: &str) -> Option<Codec> {
    use Codec::*;
    Some(match codec_id {
        "1" => Pcm,
        "mp3" => Mp3,
        "mp4a.66" | "mp4a.67" | "mp4a.68" => Mpeg2Aac,
        "mp4a.69" | "mp4a.6B" => Mp3,
        "mp4a.40.2" | "mp4a.40.02" | "mp4a.40.5" | "mp4a.40.05" | "mp4a.40.29" => Mpeg4Aac,
        "mp4a.40.42" => Mpeg4XheAac,
        "ac-3" | "mp4a.a5" | "mp4a.A5" => Ac3,
        "ec-3" | "mp4a.a6" | "mp4a.A6" => Eac3,
        "vorbis" => Vorbis,
        "opus" | "Opus" => Opus,
        "flac" | "fLaC" => Flac,
        "vp8" | "vp8.0" => Vp8,
        "theora" => Theora,
        "dtsc" | "mp4a.a9" | "mp4a.A9" => Dts,
        "dtse" | "mp4a.ac" | "mp4a.AC" => Dtse,
        "dtsx" | "mp4a.b2" | "mp4a.B2" => DtsXp2,
        "ac-4" | "mp4a.ae" | "mp4a.AE" => Ac4,
        _ => return None,
    })
}

// MimeUtil::ParseCodecHelper (mime_util_internal.cc:760-902): the codec
// and whether the string is ambiguous. The video codec parsers (VP9, AV1,
// AVC, HEVC, Dolby Vision) are reduced to their prefixes.
fn ParseCodecHelper(mime_type_lower_case: &str, codec_id: &str) -> Option<(Codec, bool)> {
    if let Some(codec) = StringToCodec(codec_id) {
        return Some((codec, false));
    }
    if codec_id == "avc1" || codec_id == "avc3" {
        return Some((Codec::H264, true));
    }
    if codec_id == "mp4a.40" {
        return Some((Codec::Mpeg4Aac, true));
    }
    if mime_type_lower_case == "video/webm" && (codec_id == "vp9" || codec_id == "vp9.0") {
        return Some((Codec::Vp9, false));
    }
    const PREFIXED: [(&str, Codec); 11] = [
        ("vp09.", Codec::Vp9),
        ("av01.", Codec::Av1),
        ("avc1.", Codec::H264),
        ("avc3.", Codec::H264),
        ("hev1.", Codec::Hevc),
        ("hvc1.", Codec::Hevc),
        ("dvh1.", Codec::OtherVideo),
        ("dvhe.", Codec::OtherVideo),
        ("dva1.", Codec::OtherVideo),
        ("dvav.", Codec::OtherVideo),
        ("dav1.", Codec::OtherVideo),
    ];
    PREFIXED
        .iter()
        .find(|(prefix, _)| codec_id.starts_with(prefix))
        .map(|(_, codec)| (*codec, false))
}

// MimeUtil::ParseCodecStrings (mime_util_internal.cc:674-758).
fn ParseCodecStrings(mime_type_lower_case: &str, codecs: &[String]) -> Option<Vec<(Codec, bool)>> {
    if mime_type_lower_case.is_empty() && codecs.is_empty() {
        return None;
    }
    let mut valid_codecs_for_mime = None;
    if !mime_type_lower_case.is_empty() {
        let valid = ContainerCodecs(mime_type_lower_case)?;
        if valid.is_empty() {
            if !codecs.is_empty() {
                return None;
            }
            return Some(vec![(DefaultCodec(mime_type_lower_case).unwrap_or(Codec::Invalid), false)]);
        }
        if codecs.is_empty() {
            return Some(vec![match DefaultCodec(mime_type_lower_case) {
                Some(codec) => (codec, false),
                None => (Codec::Invalid, true),
            }]);
        }
        valid_codecs_for_mime = Some(valid);
    }
    let mut results = Vec::with_capacity(codecs.len());
    for codec_string in codecs {
        let (codec, ambiguous) = ParseCodecHelper(mime_type_lower_case, codec_string)?;
        if let Some(valid) = &valid_codecs_for_mime {
            if !valid.contains(&codec) {
                return None;
            }
        }
        results.push((codec, ambiguous));
    }
    Some(results)
}

// MimeUtilToAudioCodec and MimeUtil::IsCodecSupported
// (mime_util_internal.cc:904-986). The container and codec spelling belong
// to MimeUtil. Only the selected decoder services know what they can play.
fn IsCodecSupported(codec: Codec, decoders: &MediaDecoders) -> SupportsType {
    let audio = |codec| decoders.audio.as_ref().is_some_and(|a| a.supports_codec(codec));
    let video = |codec| decoders.video.as_ref().is_some_and(|v| v.SupportedCodecs().Supports(codec));
    let supported = match codec {
        Codec::Pcm => audio(AudioCodec::Pcm),
        Codec::Mp3 => audio(AudioCodec::Mp3),
        Codec::Mpeg2Aac | Codec::Mpeg4Aac => audio(AudioCodec::Aac),
        Codec::Mpeg4XheAac => audio(AudioCodec::XheAac),
        Codec::Vorbis => audio(AudioCodec::Vorbis),
        Codec::Opus => audio(AudioCodec::Opus),
        Codec::Flac => audio(AudioCodec::Flac),
        Codec::Ac3 => audio(AudioCodec::Ac3),
        Codec::Eac3 => audio(AudioCodec::Eac3),
        Codec::Ac4 => audio(AudioCodec::Ac4),
        Codec::Dts => audio(AudioCodec::Dts),
        Codec::Dtse => audio(AudioCodec::Dtse),
        Codec::DtsXp2 => audio(AudioCodec::DtsXp2),
        Codec::H264 => video(VideoCodec::H264),
        Codec::Hevc => video(VideoCodec::Hevc),
        Codec::Vp8 => video(VideoCodec::Vp8),
        Codec::Vp9 => video(VideoCodec::Vp9),
        Codec::Av1 => video(VideoCodec::Av1),
        Codec::Invalid | Codec::Theora | Codec::OtherVideo => false,
    };
    if supported { SupportsType::Supported } else { SupportsType::NotSupported }
}

// MimeUtil::AreSupportedCodecs (mime_util_internal.cc:220-288).
fn AreSupportedCodecs(parsed_codecs: &[(Codec, bool)], decoders: &MediaDecoders) -> SupportsType {
    let mut combined_result = SupportsType::Supported;
    for &(codec, ambiguous) in parsed_codecs {
        let result = IsCodecSupported(codec, decoders);
        if result == SupportsType::NotSupported {
            return SupportsType::NotSupported;
        }
        if result == SupportsType::MaybeSupported || (result == SupportsType::Supported && ambiguous) {
            combined_result = SupportsType::MaybeSupported;
        }
    }
    combined_result
}

// MimeUtil::SplitCodecs (mime_util_internal.cc:455-464).
fn SplitCodecs(codecs: &str) -> Vec<String> {
    let trimmed = codecs.trim_matches('"');
    let split: Vec<String> = trimmed.split(',').map(|codec| codec.trim().to_owned()).collect();
    if split.len() == 1 && split[0].is_empty() {
        return Vec::new();
    }
    split
}

/// MimeUtil::IsSupportedMediaFormat (mime_util_internal.cc:546-573) as
/// MIMETypeRegistry::SupportsMediaMIMEType calls it.
pub fn SupportsMediaMIMEType(mime_type: &str, codecs: &str, decoders: &MediaDecoders) -> SupportsType {
    let mime_type_lower_case = mime_type.to_ascii_lowercase();
    // A container without an explicit codec must not advertise "maybe"
    // for a stream type the embedding did not install.
    if (decoders.audio.is_none() && decoders.video.is_none())
        || (mime_type_lower_case.starts_with("audio/") && decoders.audio.is_none())
        || (mime_type_lower_case.starts_with("video/") && decoders.video.is_none())
    {
        return SupportsType::NotSupported;
    }
    let codecs = SplitCodecs(codecs);
    let Some(parsed) = ParseCodecStrings(&mime_type_lower_case, &codecs) else {
        return SupportsType::NotSupported;
    };
    if parsed.is_empty() {
        return SupportsType::NotSupported;
    }
    if codecs.is_empty() && parsed.len() == 1 && parsed[0].0 == Codec::Invalid {
        // An ambiguous audio container is only a candidate when the
        // installed decoder supports at least one permitted codec.
        if (mime_type_lower_case.starts_with("audio/") || mime_type_lower_case == "application/ogg")
            && !ContainerCodecs(&mime_type_lower_case).is_some_and(|valid| {
                valid.into_iter().any(|codec| IsCodecSupported(codec, decoders) != SupportsType::NotSupported)
            })
        {
            return SupportsType::NotSupported;
        }
        return SupportsType::MaybeSupported;
    }
    AreSupportedCodecs(&parsed, decoders)
}

/// ContentType::GetType: the type before any parameter, trimmed.
pub fn ContentTypeType(content_type: &str) -> String {
    let stripped = content_type.trim_matches(IsHTMLSpace);
    match stripped.find(';') {
        Some(semi) => stripped[..semi].trim_matches(IsHTMLSpace).to_owned(),
        None => stripped.to_owned(),
    }
}

/// ContentType::Parameter: the value after `name=` (a quoted value up to
/// its closing quote), found leniently by substring search.
pub fn ContentTypeParameter(content_type: &str, name: &str) -> String {
    let lower = content_type.to_ascii_lowercase();
    let Some(start) = lower.find(&name.to_ascii_lowercase()) else {
        return String::new();
    };
    let Some(equals) = content_type[start..].find('=').map(|offset| start + offset) else {
        return String::new();
    };
    let quote = content_type[equals + 1..].find('"').map(|offset| equals + 1 + offset);
    let close = content_type.get(equals + 2..).and_then(|rest| rest.find('"')).map(|offset| equals + 2 + offset);
    let (from, end) = match (quote, close) {
        (Some(quote), Some(close)) if close > quote => (quote, close),
        _ => {
            let end = content_type[equals + 1..]
                .find(';')
                .map_or(content_type.len(), |offset| equals + 1 + offset);
            (equals, end)
        }
    };
    content_type.get(from + 1..end).unwrap_or("").trim_matches(IsHTMLSpace).to_owned()
}

fn IsHTMLSpace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{000c}')
}

/// HTMLMediaElement::GetSupportsType (html_media_element.cc:382-404).
pub fn GetSupportsType(content_type: &str, decoders: &MediaDecoders) -> SupportsType {
    let mime_type = ContentTypeType(content_type).to_ascii_lowercase();
    let codecs = ContentTypeParameter(content_type, "codecs");
    if mime_type.is_empty() || mime_type == "application/octet-stream" {
        return SupportsType::NotSupported;
    }
    SupportsMediaMIMEType(&mime_type, &codecs, decoders)
}

impl SupportsType {
    /// HTMLMediaElement::canPlayType.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotSupported => "",
            Self::MaybeSupported => "maybe",
            Self::Supported => "probably",
        }
    }
}

/// MimeTypeFromDataURL (platform/network/network_utils.cc): the media type
/// of a data: URL, lowercased.
pub fn MimeTypeFromDataURL(url: &str) -> String {
    let Some(rest) = url.get(..5).filter(|scheme| scheme.eq_ignore_ascii_case("data:")).map(|_| &url[5..]) else {
        return String::new();
    };
    let end = rest.find([';', ',']).unwrap_or(rest.len());
    rest[..end].trim().to_ascii_lowercase()
}

/// CanLoadURL (html_media_element.cc:293-323): whether a resource of
/// `content_type` (a `<source type>`, empty for `src`) at `url` may be
/// loaded.
pub fn CanLoadURL(url: &str, content_type: &str, decoders: &MediaDecoders) -> bool {
    let mut content_mime_type = ContentTypeType(content_type).to_ascii_lowercase();
    let content_type_codecs = ContentTypeParameter(content_type, "codecs");
    if content_mime_type.is_empty()
        || content_mime_type == "application/octet-stream"
        || content_mime_type == "text/plain"
    {
        if url.get(..5).is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:")) {
            content_mime_type = MimeTypeFromDataURL(url);
        }
    }
    if content_mime_type.is_empty() {
        return true;
    }
    if content_mime_type != "application/octet-stream" || content_type_codecs.is_empty() {
        return SupportsMediaMIMEType(&content_mime_type, &content_type_codecs, decoders) != SupportsType::NotSupported;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AudioDecoderProvider, DefaultMediaProvider, MediaPlayerFactory};
    use std::sync::Arc;
    use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder};

    struct PcmOnly;
    impl AudioDecoderProvider for PcmOnly {
        fn supports_codec(&self, codec: AudioCodec) -> bool {
            codec == AudioCodec::Pcm
        }

        fn create_decoder(&self, _: &AudioCodecParameters) -> Option<Box<dyn AudioDecoder>> {
            panic!("format queries must not open a decoder")
        }

        fn decode_file(&self, _: &[u8], _: f32) -> Result<webaudio::nodes::AudioBufferData, String> {
            panic!("format queries must not decode data")
        }
    }

    #[test]
    fn format_queries_use_the_injected_audio_decoder() {
        let provider = DefaultMediaProvider {
            audio: Some(Arc::new(PcmOnly)),
            ..DefaultMediaProvider::video_only()
        };
        let player = MediaPlayerFactory::bind(Arc::new(provider), None);
        assert_eq!(player.supports_type("audio/wav"), SupportsType::MaybeSupported);
        assert_eq!(player.supports_type("audio/wav; codecs=1"), SupportsType::Supported);
        for mime in [
            "audio/mpeg",
            "audio/webm",
            "audio/mp4; codecs=mp4a.40.2",
            "audio/ogg; codecs=opus",
            r#"video/webm; codecs="av01.0.04M.08,opus""#,
        ] {
            assert_eq!(player.supports_type(mime), SupportsType::NotSupported, "{mime}");
            assert!(!player.can_load("https://page.test/source", mime), "{mime}");
        }
        assert_eq!(player.supports_type("video/webm; codecs=av01.0.04M.08"), SupportsType::Supported);
    }
}
