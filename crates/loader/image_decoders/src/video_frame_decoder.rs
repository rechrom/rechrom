//! Platform video current-frame extraction used by the software VideoPainter.
//!
//! Chromium owns demux and decode in media/, then publishes the first frame
//! through VideoRendererImpl -> VideoFrameCompositor before VideoPainter asks
//! HTMLVideoElement to paint it. Rechrom keeps that ownership boundary: this
//! module decodes bytes, while DOM/media state owns publication and timing.

#![allow(non_snake_case)]

use std::io;

use crate::image_decoder::DecodedImage;
use image_resource::{VideoFrameDecoder, VideoFramePixels, VideoFrameResource};

const MAX_ENCODED_BYTES: usize = 256 * 1024 * 1024;
const MAX_DIMENSION: u32 = 16_384;
const MAX_DECODED_BYTES: usize = 512 * 1024 * 1024;

#[derive(Debug)]
pub struct DecodedVideoFrame {
    /// Exact Chromium/libyuv conversion used only by software VideoPainter.
    pub software_image: DecodedImage,
    /// Original decoded planes and gfx::ColorSpace producer facts used by the
    /// compositor TextureDrawQuad path.
    pub resource: VideoFrameResource,
}

/// Decodes one immutable current frame without creating an HTML media timeline.
/// The caller remains responsible for readyState/currentTime and frame revision.
// cpp: media/renderers/video_renderer_impl.cc:584-736
// cpp: media/renderers/paint_canvas_video_renderer.cc:256-341,517-523
pub fn DecodeVideoFirstFrame(
    bytes: &[u8],
    mime_type: &str,
    decoder: Option<&VideoFrameDecoder>,
) -> io::Result<DecodedVideoFrame> {
    if bytes.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cannot decode an empty video",
        ));
    }
    if bytes.len() > MAX_ENCODED_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "encoded video exceeds the current-frame byte budget",
        ));
    }
    if !matches!(mime_type, "video/mp4" | "video/quicktime" | "") {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("video current-frame decoder does not support {mime_type}"),
        ));
    }
    let decode = decoder.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "no platform video current-frame decoder is available",
        )
    })?;
    let VideoFramePixels { rgba8, resource } = decode(bytes, mime_type)?;
    let expected = (resource.width as usize)
        .checked_mul(resource.height as usize)
        .and_then(|pixels| pixels.checked_mul(4));
    if resource.width > MAX_DIMENSION
        || resource.height > MAX_DIMENSION
        || expected != Some(rgba8.len())
        || rgba8.len() > MAX_DECODED_BYTES
        || resource
            .y_plane
            .len()
            .saturating_add(resource.uv_plane.len())
            > MAX_DECODED_BYTES
        || !resource.Validate()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid video frame pixels",
        ));
    }
    Ok(DecodedVideoFrame {
        software_image: DecodedImage {
            filename_extension: None,
            width: resource.width,
            height: resource.height,
            orientation: resource.orientation,
            hot_spot: None,
            alpha_type: image_resource::PaintImageAlphaType::Premultiplied,
            animation: image_resource::PaintImageAnimationMetadata::Unavailable(
                image_resource::PaintImageMetadataUnavailable::EncodedAnimationTimeline {
                    format: "MP4 video",
                },
            ),
            animation_frames: Vec::new(),
            rgba8,
        },
        resource,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unexpected(_: &[u8], _: &str) -> io::Result<VideoFramePixels> {
        panic!("rejected input reached the platform decoder")
    }

    #[test]
    fn only_the_supplied_decoder_runs() {
        let decode = |bytes: &[u8], mime: &str| {
            assert_eq!(bytes, &[7]);
            assert_eq!(mime, "video/mp4");
            Err(io::Error::other("injected decoder"))
        };
        let err = DecodeVideoFirstFrame(&[7], "video/mp4", Some(&decode)).unwrap_err();
        assert_eq!(err.to_string(), "injected decoder");
        let err = DecodeVideoFirstFrame(&[7], "video/mp4", None).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Unsupported);
    }

    #[test]
    fn empty_video_is_rejected_before_platform_decode() {
        let error = DecodeVideoFirstFrame(&[], "video/mp4", Some(&unexpected)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn unsupported_container_is_explicit() {
        let error = DecodeVideoFirstFrame(&[1], "video/webm", Some(&unexpected)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    }
}
