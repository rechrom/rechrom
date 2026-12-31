//! Page and standalone assembly for platform/loader/fetch.
use std::rc::Rc;

pub use crate::fetch_context::{
    DocumentRequestOrigin, FetchClientSettings, FetchContext, FrameFetchSecurity,
    FrameFetchSecurityForChildFrame, RawResourceFetchOptions,
};
pub use loader_fetch::{default_resource_fetch_engine, ResourceFetcher};
pub use loader_network::xhr_transport;
pub use loader_fetch_base::{
    AwaitResource, DecodedImageResource,
    DecodedVideoFrame, FetcherTaskRunner, IResourceFetchEngine, ImageDownloads, RawResource,
    RawResourceObserver, RegisterEmbeddedImage, RequireResponse, ResourceCancellationClient,
    ResourceFetchContext, ResourceLoadEventPolicy, ResourceLoadStatus,
    ResourceLoader, ResourceMemoryDiagnostics, ResourceTimingContext, ResourceTimingInfo,
    TextTrackResource, TextTrackResourceClient,
};

pub mod decode {
    pub use loader_decode::WebFontEngine;
    pub use loader_decode::{default_decode_engine, DecodeEngine, DecodeMutation};
    pub use loader_decode_base::{
        BitmapDecoderFactory, DecodeEffect, DecodeJob, DecodeServices, DecodeWakeSlot,
        DecodedImageResource, DecodedVideoFrame, FontDecodeServices, IDecodeEngine, IWebFontEngine,
        ImageDecodeJob, VideoDecodeJob, Wake,
    };
}

/// Standalone parsing has no Page to supply decoders or a fetch context.
pub fn resource_fetch_engine_with_transport(
    loader: Rc<std::cell::RefCell<dyn loader_network::URLLoader>>,
    document_url: String,
) -> Rc<dyn IResourceFetchEngine> {
    default_resource_fetch_engine(ResourceFetchContext::new(
        loader,
        Rc::new(decode::DecodeEngine::default()),
        document_url,
        Default::default(),
    ))
}

#[cfg(test)]
mod tests;
