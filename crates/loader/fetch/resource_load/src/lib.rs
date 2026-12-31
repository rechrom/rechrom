//! One shared transfer per load. Cache handles, raw clients and loader
//! membership all observe the same identity and terminal state.
#![feature(allocator_api)]
#![allow(non_snake_case, non_camel_case_types)]

mod context;
mod lifecycle;
mod loader;
pub mod media;
mod raw;
mod timing;

pub use context::LoadContext;
pub use lifecycle::{
    FetcherCancellableTask, FetcherLoaderSets, FetcherTaskRunner, FetcherWakeTask, LoaderSet,
    ResourceCancellationClient, ResourceLoadEventPolicy,
};
pub use loader::{
    AwaitResource, LoadResponse, NextResourceLoadIdentity, RequireResponse, ResourceLoadHandle,
    ResourceLoadResult, ResourceLoadStatus, ResourceLoader, StartResource,
};
pub use raw::RawResource;
pub use timing::{ResourceTimingContext, ResourceTimingInfo};
