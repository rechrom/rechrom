//! Compatibility re-export while DocumentEngine extraction moves callers to
//! the page-independent resource boundary.
pub use loader_fetch_base::{
    AwaitResource, LoadResponse, RequireResponse, ResourceLoadResult, ResourceLoadStatus,
    ResourceLoader, StartResource,
};
