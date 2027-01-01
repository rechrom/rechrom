//! Fetch allocates each id. Only the encoded bytes need to survive dispatch.
use image_resource::{ContainerKey, EncodedImageData, ImageId};
use std::{sync::Arc, time::Instant};

/// The synchronous and scheduled paths classify the same resource.
pub struct ImageDecodeRequest<'a> {
    pub resource_id: ImageId,
    pub bytes: EncodedImageData,
    pub mime_type: &'a str,
    pub container: &'a ContainerKey,
}

pub struct VideoFrameDecodeRequest<'a> {
    pub resource_id: ImageId,
    pub bytes: Arc<[u8]>,
    pub mime_type: &'a str,
}

/// Inputs from document image clients. The image's local timeline is
/// derived from the rendering opportunity by the document image engine.
pub enum DecodeMutation {
    SetContainer {
        resource_id: ImageId,
        container: ContainerKey,
    },
    SetPreferredColorScheme {
        resource_id: ImageId,
        scheme: u8,
    },
}

impl DecodeMutation {
    pub fn ResourceId(&self) -> ImageId {
        match self {
            Self::SetContainer { resource_id, .. }
            | Self::SetPreferredColorScheme { resource_id, .. } => *resource_id,
        }
    }
}

/// Both inputs return ordered effects. Only a rendering opportunity
/// supplies a clock and borrows the calling Document's membership.
pub enum DecodeUpdate<'a> {
    Image(DecodeMutation),
    /// SVGImageChromeClient::AnimationTimerFired services only its own image
    /// (svg_image_chrome_client.cc:132–146).
    AdvanceTimelines {
        frame_time: Instant,
        begin_frame_sequence: u64,
        owned: &'a dyn Fn(ImageId) -> bool,
    },
}
