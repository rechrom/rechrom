#![feature(allocator_api)]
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
//! These clients need the CSS parser, the Document resource catalogs
//! (FontFaceCache faces and PaintImages) and the JavaScript module compiler,
//! so they sit on the assembly side. They drive the Loader's request side
//! (`loader::fetch::ResourceFetcher`, `loader::document_loader::ResourceLoader` and
//! `loader::document_loader::font_resource::FontResource`). A finished resource
//! changes its consuming owner in place (`dom::image_resource`, the font
//! engine's FontFaceCache, `DOM::FontsNeedUpdate`) and the frame's
//! `DocumentResourceHost` receives only the resulting
//! `foundation::LifecycleInvalidation` and the compositor/paint routes; the
//! Loader packages never name them.

mod css_url_reference;
mod connected_resources;
pub mod preload;
mod script_fetch_options;
pub use script_fetch_options::{ParserDisposition, ScriptFetchOptions};
/// FrameFetchContext's security inputs (core/loader/frame_fetch_context.cc).
pub mod frame_fetch_context;
/// PingLoader (core/loader/ping_loader.cc).
pub mod ping_loader;
mod module_resources;
mod link_style;
pub use link_style::{IsCurrentLinkStyle, LinkStyleEvent, LinkStyleSignature};
mod resource_fetcher;
pub mod responsive_image;
/// VideoFrameSubmitter: the media elements' child Surfaces.
pub mod video_frame_submitter;

pub use css_url_reference::ResolveCSSStyleSheetURLs;
pub use connected_resources::{
    ConnectedResourceDiscovery, ConnectedResourceEffects, ConnectedScriptPreparer,
};
pub use module_resources::{ModuleLoadError, ModuleResources};
pub use resource_fetcher::{
    DocumentResourceFetcher, DocumentResourceFetcherClient, DocumentResourceHost,
    FontFaceSourceInput, LazyLoadImageObserver, LazyLoadedAutoSizedImgResizeObserverDelegate,
    IconURL, LinkPreloadEvent, ImageResourceRequestFacts, ImageResourceResponseFacts, RawResourceFetchOptions,
    ResourceCacheValidationSuppressor, ResponsiveImageInput, ResponsiveImageSourceInput,
    StyleSheetImportFailure, StyleSheetImportLoad, StyleSheetImportPoll,
};

/// A parsed CSSOM sheet the document adopts from outside the parser (a
/// script-inserted or host-supplied sheet), with the base URL its relative
/// references resolve against. It reaches the document only through
/// `DocumentResourceFetcher::AddParsedStyleSheet`.
#[derive(Clone, Default)]
pub struct CSSOMMutation {
    pub style_sheet: cssom::CSSStyleSheet,
    pub base_url: String,
}

#[cfg(test)]
mod loading_tests;

#[cfg(test)]
mod module_resources_tests;
