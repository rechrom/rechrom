//! Page and standalone assembly for platform/loader/fetch.
use std::rc::Rc;

pub use document_fetch::{
    DocumentRequestOrigin, FetchClientSettings, FetchContext, FrameFetchSecurity,
    FrameFetchSecurityForChildFrame, RawResourceFetchOptions,
};
pub use fetcher::{default_resource_fetch_engine, ResourceFetcher};
pub use transport::xhr_transport;
pub use resources::{
    AwaitResource, DecodedImageResource,
    DecodedVideoFrame, FetcherTaskRunner, IResourceFetchEngine, ImageDownloads, RawResource,
    RawResourceObserver, RegisterEmbeddedImage, RequireResponse, ResourceCancellationClient,
    ResourceFetchContext, ResourceLoadEventPolicy, ResourceLoadStatus,
    ResourceLoader, ResourceMemoryDiagnostics, ResourceTimingContext, ResourceTimingInfo,
    TextTrackResource, TextTrackResourceClient,
};

pub mod decode {
    pub use decoder::{
        default_decode_engine, BitmapDecodeEngine, DecodeEngine, DecodeMutation, DecodeParts,
        DocumentImageEngine, WebFontEngine,
    };
    pub use decode_contracts::{
        BitmapDecoderFactory, DecodeEffect, DecodeJob, DecodeServices, DecodeWakeSlot,
        DecodedImageResource, DecodedVideoFrame, DeferredImageDecoder, FontDecodeServices,
        IBitmapDecodeEngine, IDecodeEngine, IDocumentImageEngine, IWebFontEngine, ImageDecodeJob,
        VideoDecodeJob, Wake,
    };
}

/// Standalone parsing has no Page to supply decoders or a fetch context.
pub fn resource_fetch_engine_with_transport(
    loader: Rc<std::cell::RefCell<dyn transport::URLLoader>>,
    document_url: String,
) -> Rc<dyn IResourceFetchEngine> {
    default_resource_fetch_engine(ResourceFetchContext::new(
        loader,
        Rc::new(decode::DecodeEngine::default()),
        document_url,
        Default::default(),
    ))
}
