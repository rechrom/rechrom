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
mod raw;
mod tracks;
pub use raw::RawResourceObserver;
pub use tracks::{TextTrackResource, TextTrackResourceClient};

pub use decode_contracts::{DecodedImageResource, DecodedVideoFrame};
pub use resource_load::{
    media as media_resource_info, AwaitResource, FetcherCancellableTask, FetcherLoaderSets,
    FetcherTaskRunner, FetcherWakeTask, LoadResponse, LoaderSet, RawResource, RequireResponse,
    ResourceCancellationClient, ResourceLoadEventPolicy, ResourceLoadHandle, ResourceLoadResult,
    ResourceLoadStatus, ResourceLoader, ResourceTimingContext, ResourceTimingInfo, StartResource,
};
