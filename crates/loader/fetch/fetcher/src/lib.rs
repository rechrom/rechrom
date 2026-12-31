//! Default document fetcher. The loading loop and document packages
//! depend only on resources and receive the selected engine.
#![allow(non_snake_case, non_camel_case_types)]

mod engine;
#[cfg(test)]
mod test_decoder;
mod lifecycle;
mod raw;
mod tracks;

pub use engine::ResourceFetcher;
use resources::{
    IResourceFetchEngine, RawResource, ResourceFetchContext, ResourceLoadEventPolicy,
    ResourceLoadStatus, ResourceLoader, TextTrackResource, TextTrackResourceClient,
};
use std::rc::Rc;

pub fn default_resource_fetch_engine(
    context: ResourceFetchContext,
) -> Rc<dyn IResourceFetchEngine> {
    Rc::new(ResourceFetcher::WithContext(context))
}
