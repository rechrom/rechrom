#![feature(allocator_api)]
#![allow(non_snake_case, non_camel_case_types)]

//! Page-independent resource loading, identity and decoding.
//!
//! Each `ResourceFetcher` belongs to one document/open operation and owns its
//! request context over shared transport and decoder services. It does not know
//! about DOM, CSSOM, layout, paint, tiles, windows or threads.

pub mod decode;
pub mod xhr_transport;
mod assembly;
mod context;
mod engine;
pub use assembly::{default_resource_fetch_engine, resource_fetch_engine_with_transport, IResourceFetchEngine};
pub use context::ResourceFetchContext;
mod image_download;
pub use image_download::{ImageDownloadId, ImageDownloadResult, ImageDownloads};
pub use xhr_transport::xml_http_request_transport::*;
mod fetcher_lifecycle;
pub use fetcher_lifecycle::{
    FetcherCancellableTask, FetcherTaskRunner, FetcherWakeTask, ResourceCancellationClient,
    ResourceLoadEventPolicy,
};
mod raw_resource;
mod text_track_resource;
pub use text_track_resource::{TextTrackResource, TextTrackResourceClient};
mod resource_loader;
mod resource_timing;
pub use raw_resource::{RawResource, RawResourceObserver};
pub use resource_timing::{ResourceTimingContext, ResourceTimingInfo};

pub use crate::decode::{DecodeEffect, DecodeMutation, DecodedImageResource, DecodedVideoFrame};
pub use engine::{RegisterEmbeddedImage, ResourceFetcher, ResourceMemoryDiagnostics};
pub use resource_loader::{
    AwaitResource, LoadResponse, RequireResponse, ResourceLoadResult, ResourceLoadStatus,
    ResourceLoader, StartResource,
};


pub mod media_resource_info;
