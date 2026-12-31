#![feature(allocator_api)]
#![allow(non_snake_case, non_camel_case_types)]

//! Shared fetch contracts, document context and original transfer handles.
//! The selected engine owns cache reuse, quotas and in-flight membership.

mod assembly;
mod context;
pub use assembly::{IResourceFetchEngine, RegisterEmbeddedImage, ResourceMemoryDiagnostics};
pub use context::ResourceFetchContext;
mod image_download;
pub use image_download::{ImageDownloadId, ImageDownloadResult, ImageDownloads};
mod fetcher_lifecycle;
pub use fetcher_lifecycle::{
    FetcherCancellableTask, FetcherLoaderSets, FetcherTaskRunner, FetcherWakeTask, LoaderSet,
    ResourceCancellationClient, ResourceLoadEventPolicy,
};
mod raw_resource;
mod text_track_resource;
pub use text_track_resource::{TextTrackResource, TextTrackResourceClient};
mod resource_loader;
mod resource_timing;
pub use raw_resource::{RawResource, RawResourceObserver};
pub use resource_timing::{ResourceTimingContext, ResourceTimingInfo};

pub use loader_decode_base::{DecodedImageResource, DecodedVideoFrame};
pub use resource_loader::{
    AwaitResource, LoadResponse, RequireResponse, ResourceLoadHandle, ResourceLoadResult,
    ResourceLoadStatus, ResourceLoader, StartResource,
};

pub mod media_resource_info;
