#![feature(allocator_api)]
#![allow(non_snake_case, non_camel_case_types)]

//! Shared fetch contracts, document context and original transfer handles.
//! The selected engine owns cache reuse, quotas and in-flight membership.

mod assembly;
mod context;
pub use assembly::{IResourceFetchEngine, RegisterEmbeddedImage, ResourceMemoryDiagnostics};
pub use context::ResourceFetchContext;
mod downloads;
pub use downloads::{ImageDownloadId, ImageDownloadResult, ImageDownloads};
mod lifecycle;
pub use lifecycle::{
    FetcherCancellableTask, FetcherLoaderSets, FetcherTaskRunner, FetcherWakeTask, LoaderSet,
    ResourceCancellationClient, ResourceLoadEventPolicy,
};
mod raw;
mod tracks;
pub use tracks::{TextTrackResource, TextTrackResourceClient};
mod loader;
mod timing;
pub use raw::{RawResource, RawResourceObserver};
pub use timing::{ResourceTimingContext, ResourceTimingInfo};

pub use decode_jobs::{DecodedImageResource, DecodedVideoFrame};
pub use loader::{
    AwaitResource, LoadResponse, RequireResponse, ResourceLoadHandle, ResourceLoadResult,
    ResourceLoadStatus, ResourceLoader, StartResource,
};

pub mod media_resource_info;
