//! Default document fetcher. The loading loop and document packages
//! depend only on loader_fetch_base and receive the selected engine.
#![allow(non_snake_case, non_camel_case_types)]

mod engine;
mod fetcher_lifecycle;
mod raw_resource;
mod text_track_resource;
pub mod xhr_transport;

pub use engine::ResourceFetcher;
use loader_fetch_base::{
    IResourceFetchEngine, RawResource, ResourceFetchContext, ResourceLoadEventPolicy,
    ResourceLoadStatus, ResourceLoader, TextTrackResource, TextTrackResourceClient,
};
use std::rc::Rc;

pub fn default_resource_fetch_engine(
    context: ResourceFetchContext,
) -> Rc<dyn IResourceFetchEngine> {
    Rc::new(ResourceFetcher::WithContext(context))
}
