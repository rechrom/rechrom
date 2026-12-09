#![allow(non_snake_case)]

//! The image-resource completion owner methods that do not write Layout's
//! image catalog. The completions that also write the PaintImage catalog live in
//! `dom::image_resource`, above Layout, and re-export this one.

use foundation::LifecycleInvalidation;

use crate::persistent_document::DOM;

/// ImageLoader::ImageNotifyFinished with an errored content
/// (core/loader/image_loader.cc:763) after ResourceFetcher::HandleLoaderError
/// (platform/loader/fetch/resource_fetcher.cc:2680). Like successful
/// completion, the document marks the actual image clients for an
/// immutable-style refresh when the failure changed them.
pub fn ImageNotifyFailed(owner: &mut DOM, source: String) -> LifecycleInvalidation {
    if owner.GetDocumentMut().SetImageResourceFailed(source) {
        LifecycleInvalidation::STYLE | LifecycleInvalidation::LAYOUT
    } else {
        LifecycleInvalidation::NONE
    }
}
