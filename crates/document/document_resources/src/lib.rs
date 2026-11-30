#![allow(non_snake_case, non_camel_case_types)]
//! Document-side resource clients: the ResourceClient owners Chromium keeps
//! next to the objects that consume a finished resource, not in
//! DocumentLoader.
//!
//! - stylesheets: LinkStyle / StyleElement parse the finished sheet
//!   (core/html/link_style.cc, core/css/style_sheet_contents.cc ParseString);
//! - images: ImageLoader (core/loader/image_loader.cc);
//! - web fonts: FontFace / CSSFontFace / RemoteFontFaceSource
//!   (core/css/font_face.cc, core/css/remote_font_face_source.cc);
//! - module scripts: ModuleScriptLoader / ModuleMap
//!   (core/loader/modulescript/module_script_loader.cc).
//!
//! These clients need the CSS parser, the Layout resource catalog
//! (`ConstraintSpace` fonts and images), the JavaScript module compiler and
//! `page_mutation`, so they sit on the assembly side. They drive the Loader's
//! request side (`resource::ResourceFetcher`, `document_loader::ResourceLoader`
//! and `document_loader::font_resource::FontResource`) and hand finished
//! resources to Page as `page_mutation::ResourceMutation` values; the Loader
//! packages never name them.

mod css_url_reference;
mod module_resources;
mod resource_fetcher;

pub use css_url_reference::ResolveCSSStyleSheetURLs;
pub use module_resources::{ModuleLoadError, ModuleResources};
pub use resource_fetcher::{
    DocumentResourceFetcher, DocumentResourceFetcherClient, FontFaceSourceInput,
    ImageResourceRequestFacts, ImageResourceResponseFacts, RawResourceFetchOptions,
    ResourceCacheValidationSuppressor, ResponsiveImageInput, ResponsiveImageSourceInput,
    StyleSheetImportFailure, StyleSheetImportLoad, StyleSheetImportPoll,
};

#[cfg(test)]
mod loading_tests;

#[cfg(test)]
mod module_resources_tests;
