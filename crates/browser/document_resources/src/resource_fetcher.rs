#![allow(non_snake_case)]
//! Source Page resource state. Page supplies mutation and event delivery, so
//! decoding and polling do not replace the source DOM/dirty/task lifecycle.
mod font_face_resources;
mod link_preload;
pub use link_preload::LinkPreloadEvent;
pub use font_face_resources::FontFaceSourceInput;
mod raw_resource_fetcher;
mod svg_resource_document;
mod image_downloader;
mod embedded_image;
pub use image_downloader::IconURL;
use foundation::StableSort;
use loader::document_loader::{DecodeText, RequireResponse, ResolveUrl, ResourceLoadResult, ResourceLoader};
use cssom::{CSSFontFaceRule, CSSStyleSheet};
use dom::font_loading::WEB_FONT_RESOURCES;
use style_values::css_registry::{CSSModule, CSS_REGISTRY};
use loader::fetch::decode::{DecodeEffect, DecodeMutation};
use dom::{Document, DOM};
use image_resource::{
    ContainerKey, DocumentPaintContent, PaintImageContent,
};
use layout::values::{FontFace, FrameEnvironment, PaintImage};
use foundation::LifecycleInvalidation;
pub use raw_resource_fetcher::RawResourceFetchOptions;
use loader::fetch::{DecodedImageResource, IResourceFetchEngine};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    io,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use loader::network::{ReferrerPolicy, RequestDestination, URLRequest};

/// The frame that hosts this fetcher's Document. Resource completion changes
/// the document's own owners in place inside the fetcher (ImageResourceContent
/// observers, FontFaceCache, HTMLMediaElement); the host only receives what
/// those owners cannot hold: the lifecycle phases they made dirty, the
/// compositor and paint routes of a new video or document-image frame, and
/// the embedder's failure notification. One implementation per frame kind
/// (the local root's Page and a child frame's DocumentLoader).
pub trait DocumentResourceHost {
    /// Document::ScheduleLayoutTreeUpdate / LocalFrameView::ScheduleAnimation
    /// for the phases the owner already marked.
    fn InvalidateLifecycle(&self, invalidation: LifecycleInvalidation);
    /// WebMediaPlayer::Repaint hands the new frame to VideoFrameCompositor
    /// (third_party/blink/renderer/platform/media/web_media_player_impl.cc);
    /// the element's metadata and software fallback were already updated.
    fn PresentVideoFrame(&self, node_id: u64, resource: image_resource::VideoFrameResource);
    /// The paint-side ImageResourceObserver::ImageChanged for a new
    /// document-image frame whose content owner was already updated.
    fn DocumentImageFrameChanged(&self, frame: Arc<image_resource::DocumentImageFrame>);
    /// FrameLoader client notification of a failed subresource.
    fn DidFailResource(&self, url: &str, error: &str);
}

/// Page's native event delivery for this fetcher's Document, plus the frame
/// host its resources report to. They are required; absent callbacks cannot
/// silently complete a resource.
pub trait DocumentResourceFetcherClient {
    fn Host(&self) -> &dyn DocumentResourceHost;
    fn DispatchImageEvent(&mut self, id: u64, loaded: bool);
    fn DispatchStyleSheetEvent(&mut self, event: crate::LinkStyleEvent);
    fn HasJavaScript(&self) -> bool;
}
// cpp: browser/browser.cc:1104-1112
struct PendingFontFace {
    metadata: font_face_resources::FontFaceTransportMetadata,
    owner: Rc<dom::font_loading::FontFace>,
    sources: Vec<font_face_resources::FaceSource>,
    next_url: usize,
    selected: bool,
    resource: Option<Rc<loader::document_loader::font_resource::FontResource>>,
    decoded: Option<font_engine::embedder::SharedFontBytes>,
    published: bool,
    dirty: bool,
    local_face: Option<FontFace>,
    compiled: Option<Rc<style_parser::font_face_descriptors::CompiledFontFaceDescriptors>>,
}
// cpp: browser/browser.cc:1241-1245
pub struct ImageResourceRequestFacts {
    pub url: Option<Rc<url::Url>>,
    pub is_automatic_upgrade: bool,
    /// The same immutable ResourceBuffer passed into its owning decoder.
    pub response: Option<Rc<ImageResourceResponseFacts>>,
}
pub struct ImageResourceResponseFacts {
    pub bytes: image_resource::EncodedImageData,
    pub mime_type: String,
    pub content_disposition: String,
}
struct PendingImage {
    source: String,
    url: String,
    resource: ResourceLoader,
    content: Rc<dom::persistent_document::DOMImageResourceContent>,
    decode: Option<loader::fetch::decode::ImageDecodeJob>,
    response_mime_type: Option<String>,
    is_cors_same_origin: Option<bool>,
    content_dpr: Option<f64>,
    blocks_load: bool,
}

struct PendingVideo {
    node_id: u64,
    url: String,
    resource: ResourceLoader,
    decode: Option<loader::fetch::decode::VideoDecodeJob>,
    is_cors_same_origin: Option<bool>,
}

// cpp: third_party/blink/renderer/core/html/link_style.h;
//      third_party/blink/renderer/core/loader/resource/css_style_sheet_resource.h
struct PendingStyleSheet {
    owner_node_id: u64,
    signature: Rc<str>,
    url: String,
    resource: Option<ResourceLoader>,
    base: String,
    sheet: Option<CSSStyleSheet>,
    imports: Vec<PendingStyleSheetImport>,
    load_failed: bool,
    alternate: bool,
    title: String,
    media: String,
}

struct PendingStyleSheetImport {
    request: style::CSSStyleSheetImportRequest,
    url: String,
    resource: ResourceLoader,
}

/// Outstanding child resources for one parser-owned stylesheet. The parent
/// sheet remains with the parser; each request retains the original typed
/// `@import` rule and attaches the loaded child directly to that rule.
pub struct StyleSheetImportLoad {
    failed: bool,
    imports: Vec<PendingStyleSheetImport>,
}

impl StyleSheetImportLoad {
    /// A failed child remains an error even when later imports succeed.
    pub fn Failed(&self) -> bool {
        self.failed
    }
    /// Whether no @import child is still loading.
    pub fn IsComplete(&self) -> bool {
        self.imports.is_empty()
    }
}

/// A sheet committed while its @import children load: the parsed sheet's
/// identity and the (identity, revision) the Document holds for it.
struct LoadingStyleSheet {
    parsed_identity: u64,
    committed: (u64, u64),
}

pub struct StyleSheetImportFailure {
    pub url: String,
    pub error: String,
}

pub struct StyleSheetImportPoll {
    pub complete: bool,
    pub failures: Vec<StyleSheetImportFailure>,
}

struct DeferredImage {
    request: URLRequest,
    source: String,
    url: String,
}

struct ReferencedImageOwners {
    key: Option<(dom::Node, u64)>,
    // Resource loading observes shadow-including document order. Cache only
    // owner positions and HTMLImageElement membership; current selections and
    // resolved-style dependencies are still read on every lifecycle pass.
    order: HashMap<usize, usize>,
    image_nodes: Vec<usize>,
}

fn SVGImageViewSpecification(source: &str) -> &str {
    source.rsplit_once('#').map_or("", |(_, fragment)| fragment)
}

/// HTML image attributes in document order. The parser's speculative scanner
/// can supply these without creating DOM nodes or borrowing Style internals.
#[derive(Clone, Debug, Default)]
pub struct ResponsiveImageSourceInput {
    pub srcset: Option<String>,
    pub sizes: Option<String>,
    pub media: Option<String>,
    pub image_type: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ResponsiveImageInput {
    pub src: Option<String>,
    pub srcset: Option<String>,
    pub sizes: Option<String>,
    /// Only source siblings preceding the image in its parent picture.
    pub picture_sources: Vec<ResponsiveImageSourceInput>,
    pub allows_auto_sizes: bool,
    /// Last rendered content-box width after absolute-zoom adjustment. A
    /// speculative image has no rendered width and leaves this unset.
    pub auto_size: Option<f64>,
    pub lazy: bool,
}

pub type PreloadImageSelector =
    dyn Fn(
        &ResponsiveImageInput,
        &dyn Fn(&str) -> bool,
    ) -> Option<dom::persistent_document::ResponsiveImageSelection>;

pub type ResponsiveImageSelector =
    dyn Fn(
        &Document,
        usize,
        &dyn Fn(&str) -> bool,
    ) -> Option<dom::persistent_document::ResponsiveImageSelection>;

type RequestList<T> = Vec<T, memory_allocator::MemoryAllocator>;
type RequestSet<T> = HashSet<T, std::hash::RandomState, memory_allocator::MemoryAllocator>;
type RequestMap<K, V> = HashMap<K, V, std::hash::RandomState, memory_allocator::MemoryAllocator>;

/// The document side of resource loading: the pending sheets, images, videos
/// and fonts this document waits for, applied to its DOM when they finish
/// (Chromium's ResourceClients: LinkStyle, ImageLoader, FontFace loading).
/// Requests go through the per-document `loader::fetch::ResourceFetcher`.
// Rust separates the resource-owned fields of Page::Impl while retaining the
// same document and constraint handles, not serialized/copied DOM data.
// cpp: browser/browser.cc:1774-1798
pub struct DocumentResourceFetcher {
    style_sheet_allocators: cssom::StyleSheetAllocators,
    raw_fetch: raw_resource_fetcher::RawFetchContext,
    html_images: Rc<html_image_loader::HTMLImageFetchContext>,
    archive: Option<Rc<dyn std::any::Any>>,
    style_sheet_receiver: RefCell<Option<Rc<dyn Fn(&mut Document, CSSStyleSheet)>>>,
    /// The sheets committed for their owner while their @import children
    /// load (CSSStyleSheet::IsLoading), by owner node: the identity and
    /// revision committed, so the loaded sheet replaces only that one.
    loading_style_sheets: RefCell<RequestMap<u64, LoadingStyleSheet>>,
    engine: Rc<dyn IResourceFetchEngine>,
    allow_stale_resources: std::cell::Cell<bool>,
    document: Rc<RefCell<DOM>>,
    /// The Document's ImageResourceContent catalog (its PaintImages, shared
    /// by reference count). The fetcher's own state: the frame hands Layout
    /// the catalog through `LayoutMutation::ImagesChanged`.
    images: RefCell<Arc<[PaintImage]>>,
    /// The environment facts the Document's resource clients read, from
    /// the Page's `FrameEnvironment` (`SetFrameEnvironment`): the device
    /// scale image decodes read, and the FontCache (FontCache::Get) whose
    /// FontFaceCache the Document's web fonts register with; Layout reads
    /// the resolved faces from the same engine (`FontCatalogChanged`).
    device_pixel_ratio: Cell<f64>,
    font_engine: RefCell<Option<font_engine::FontEngineHandle>>,
    /// The system-font query outbox the Document's web fonts register with
    /// (the environment's collector, or the Document's own until one is
    /// supplied).
    font_queries: RefCell<Option<font_engine::system::FontQueryCollector>>,
    base_url: RefCell<Rc<dom::document_base_url::DocumentURLValue>>,
    image_request_urls: RefCell<RequestMap<String, Rc<ImageResourceRequestFacts>>>,
    style_preloads: link_preload::StylePreloads,
    pending_style_sheets: RefCell<RequestList<PendingStyleSheet>>,
    pending_svg_resource_documents: RefCell<RequestList<svg_resource_document::PendingSVGResourceDocument>>,
    loaded_image_sources: Rc<RefCell<RequestSet<String>>>,
    referenced_image_owners: RefCell<Option<ReferencedImageOwners>>,
    pending_images: RefCell<RequestList<PendingImage>>,
    pending_videos: RefCell<RequestList<PendingVideo>>,
    attempted_video_nodes: RefCell<RequestSet<u64>>,
    deferred_images: RefCell<RequestList<DeferredImage>>,
    document_image_sources: RefCell<RequestMap<u64, String>>,
    responsive_image_selector: RefCell<Option<Rc<ResponsiveImageSelector>>>,
    preload_image_selector: RefCell<Option<Rc<PreloadImageSelector>>>,
    preload_media_matcher: RefCell<Option<Rc<dyn Fn(&str) -> bool>>>,
    // The SVG document fetcher uses the same frame security source.
    fetch_security: RefCell<Option<Rc<dyn Fn(&Document) -> Arc<loader::network::fetch_policy::RawFetchSecurityContext>>>>,
    font_loading: [font_face_resources::FontFetchContext; WEB_FONT_RESOURCES as usize],
    /// The main world's Modulator (its module map) that
    /// PreloadHelper::ModulePreloadIfNeeded reaches through
    /// `Modulator::From(ToScriptStateForMainWorld(frame))`; the script
    /// scheduler installs it with this fetcher.
    modulator: RefCell<Option<std::rc::Weak<crate::ModuleResources>>>,
}
/// ResourceFetcher.h:776-799. The guard owns the exact fetcher and restores
/// its previous policy across listener reentry and nested clipboard commands.
pub struct ResourceCacheValidationSuppressor {
    fetcher: Rc<DocumentResourceFetcher>,
    previous: bool,
}
impl Drop for ResourceCacheValidationSuppressor {
    fn drop(&mut self) {
        self.fetcher.allow_stale_resources.set(self.previous);
    }
}
impl DocumentResourceFetcher {
    /// Document::Shutdown / ResourceFetcher::ClearContext. The original
    /// resource owner performs synchronous cancellation before the Window's
    /// task sources are retired; its keepalive transfer remains independent.
    pub fn DetachDocumentFetchContext(&self) -> io::Result<()> {
        self.style_preloads.Clear();
        self.engine.StopFetching()?;
        self.engine.clone().ClearFetchContext()
    }
    /// A native child Document gets its own FetchContext/URL/referrer and
    /// cancellation owner, sharing only the original transport/decode service
    /// and immutable Page resource namespace through ResourceFetcher::ForDocument.
    pub fn ForChildDocument(
        &self,
        document: Rc<RefCell<DOM>>,
        environment: &FrameEnvironment,
        base_url: String,
    ) -> (Rc<Self>, Rc<dyn IResourceFetchEngine>) {
        let engine = self.engine.ForDocument(base_url.clone());
        let fetcher = self.ForChildDocumentWithFetcher(engine.clone(), document, environment);
        (fetcher, engine)
    }
    /// The request context a child navigation uses before its Document
    /// commits. Like the main frame's provisional loader it has no document
    /// URL yet. LoaderEngine::CommitURL installs the response URL.
    pub fn ChildNavigationFetcher(&self) -> Rc<dyn IResourceFetchEngine> {
        self.engine.ForDocument(String::new())
    }
    /// The committed child Document's resource clients over the request
    /// context its navigation already used.
    pub fn ForChildDocumentWithFetcher(
        &self,
        engine: Rc<dyn IResourceFetchEngine>,
        document: Rc<RefCell<DOM>>,
        environment: &FrameEnvironment,
    ) -> Rc<Self> {
        let fetcher = Rc::new(Self::WithEngine(engine, document, environment));
        // Share stateless selection services; each receiving FetchContext still
        // reads its own Document, catalog, policy and pending requests.
        *fetcher.responsive_image_selector.borrow_mut() =
            self.responsive_image_selector.borrow().clone();
        *fetcher.preload_image_selector.borrow_mut() = self.preload_image_selector.borrow().clone();
        *fetcher.preload_media_matcher.borrow_mut() = self.preload_media_matcher.borrow().clone();
        fetcher
    }
    pub fn SuppressCacheValidation(self: &Rc<Self>) -> ResourceCacheValidationSuppressor {
        let previous = self.allow_stale_resources.replace(true);
        ResourceCacheValidationSuppressor {
            fetcher: self.clone(),
            previous,
        }
    }
    pub fn HasArchive(&self) -> bool {
        self.archive.is_some()
    }
    /// The Document's FrameFetchContext for resource timing
    /// (FrameFetchContext::AddResourceTiming, frame_fetch_context.cc:
    /// 503-517), installed on this Document's ResourceFetcher.
    pub fn SetResourceTimingContext(
        &self,
        context: Option<Rc<dyn loader::fetch::ResourceTimingContext>>,
    ) {
        self.engine.Context().SetResourceTimingContext(context);
    }

    /// Same execution-context policy used by every outgoing request. HTTP and
    /// meta-referrer producers update this ResourceFetcher owner in place.
    pub fn ReferrerPolicyReadHandle(
        &self,
    ) -> weborigin::referrer_policy::ReferrerPolicyReadHandle {
        self.engine.Context().ReferrerPolicyReadHandle()
    }
    pub fn ReferrerPolicy(&self) -> ReferrerPolicy {
        self.engine.Context().ReferrerPolicy()
    }
    pub fn MemoryDiagnostics(&self) -> loader::fetch::ResourceMemoryDiagnostics {
        self.engine.MemoryDiagnostics()
    }
    /// The Document's resource catalog after the Page's environment changed
    /// (Page::SetDeviceScaleFactor / Settings, or a new outermost Document's
    /// FontCache): the device scale its decodes read and the FontCache and
    /// query outbox its font faces register with.
    pub fn SetFrameEnvironment(&self, environment: &FrameEnvironment) {
        self.device_pixel_ratio.set(environment.device_pixel_ratio);
        *self.font_engine.borrow_mut() = environment.font_engine.clone();
        *self.font_queries.borrow_mut() = environment.font_queries.clone();
    }
    /// ImageResourceContent's current catalog of this Document (shared by
    /// reference count), for `LayoutMutation::ImagesChanged`.
    pub fn Images(&self) -> Arc<[PaintImage]> {
        self.images.borrow().clone()
    }
    /// The system-font query outbox the Document's web fonts register with.
    pub fn FontQueries(&self) -> Option<font_engine::system::FontQueryCollector> {
        self.font_queries.borrow().clone()
    }
    pub(crate) fn ParseStyleSheet(&self, css: &str, base: &str) -> CSSStyleSheet {
        style::mutation::ParseCSSWithBaseIn(css, base, &self.style_sheet_allocators)
    }

    pub fn WithEngine(
        engine: Rc<dyn IResourceFetchEngine>,
        document: Rc<RefCell<DOM>>,
        environment: &FrameEnvironment,
    ) -> Self {
        let base_url = document.borrow().GetDocument().BaseURL();
        // LoaderFactoryForFrame::CreateURLLoader (loader_factory_for_frame.cc:
        // 180-202), PublicURLManager::Resolve (public_url_manager.cc:220-227).
        // Bind the Window's existing partition-aware manager. In particular
        // the transport must not keep the Window or its registry alive.
        let urls = document.borrow().GetDocument().SecurityContext().PublicURLManager().clone();
        let store = Rc::downgrade(&urls);
        let factory = loader::network::BlobURLLoaderFactory::new(move |url| {
            let blob = store.upgrade()?.Read(url)?;
            Some(loader::network::BlobURLData {
                bytes: blob.bytes.clone(),
                content_type: blob.content_type.clone(),
            })
        });
        engine.Context().Loads().SetBlobURLLoaderFactory(Rc::new(RefCell::new(factory)));
        let requests = engine.Context().allocator().child("ResourceRequests");
        let html_images = Rc::new(html_image_loader::HTMLImageFetchContext::default());
        let loaded_image_sources: Rc<RefCell<RequestSet<String>>> =
            Rc::new(RefCell::new(HashSet::new_in(requests.clone())));
        let cache = Rc::downgrade(&engine);
        let images = Rc::downgrade(&html_images);
        let sources = Rc::downgrade(&loaded_image_sources);
        urls.SetRemoveURLFromMemoryCache(move |url| {
            if let Some(images) = images.upgrade() {
                images.RemoveURLFromMemoryCache(url);
            }
            if let Some(sources) = sources.upgrade() {
                sources.borrow_mut().remove(url);
            }
            if let Some(engine) = cache.upgrade() {
                engine.RemoveURLFromMemoryCache(url);
            }
        });
        let raw_fetch = raw_resource_fetcher::RawFetchContext::new(
            document.borrow().GetDocument(),
            engine.as_ref(),
        );
        let style_sheet_allocators = document.borrow().GetDocument().StyleSheetAllocators().clone();
        let fetcher = Self {
            style_sheet_allocators,
            allow_stale_resources: std::cell::Cell::new(false),
            raw_fetch,
            html_images,
            archive: None,
            style_sheet_receiver: RefCell::new(None),
            loading_style_sheets: RefCell::new(HashMap::new_in(requests.clone())),
            engine,
            document,
            images: RefCell::new(Arc::from(Vec::<PaintImage>::new())),
            device_pixel_ratio: Cell::new(1.0),
            font_engine: RefCell::new(None),
            font_queries: RefCell::new(None),
            base_url: RefCell::new(base_url),
            image_request_urls: RefCell::new(HashMap::new_in(requests.clone())),
            style_preloads: link_preload::StylePreloads::new(requests.clone()),
            pending_style_sheets: RefCell::new(Vec::new_in(requests.clone())),
            pending_svg_resource_documents: RefCell::new(Vec::new_in(requests.clone())),
            loaded_image_sources,
            referenced_image_owners: RefCell::new(None),
            pending_images: RefCell::new(Vec::new_in(requests.clone())),
            pending_videos: RefCell::new(Vec::new_in(requests.clone())),
            attempted_video_nodes: RefCell::new(HashSet::new_in(requests.clone())),
            deferred_images: RefCell::new(Vec::new_in(requests.clone())),
            document_image_sources: RefCell::new(HashMap::new_in(requests.clone())),
            responsive_image_selector: RefCell::new(None),
            preload_image_selector: RefCell::new(None),
            preload_media_matcher: RefCell::new(None),
            fetch_security: Default::default(),
            font_loading: Default::default(),
            modulator: RefCell::new(None),
        };
        crate::frame_fetch_context::InstallFrameFetchSecurity(&fetcher, fetcher.document.clone());
        fetcher.SetFrameEnvironment(environment);
        fetcher
    }
    pub fn ImageResourceRequest(&self, source: &str) -> Option<Rc<ImageResourceRequestFacts>> {
        self.image_request_urls.borrow().get(source).cloned()
    }
    fn RetainImageResponseURL(
        &self,
        source: &str,
        url: &str,
        bytes: image_resource::EncodedImageData,
        mime_type: String,
        content_disposition: String,
    ) {
        let previous = self
            .image_request_urls
            .borrow()
            .get(source)
            .cloned()
            .expect("image request precedes response");
        self.image_request_urls.borrow_mut().insert(
            source.to_owned(),
            Rc::new(ImageResourceRequestFacts {
                url: url::Url::parse(url).ok().map(Rc::new),
                is_automatic_upgrade: previous.is_automatic_upgrade,
                response: Some(Rc::new(ImageResourceResponseFacts {
                    bytes,
                    mime_type,
                    content_disposition,
                })),
            }),
        );
    }
    fn StartImageRequest(
        &self,
        source: &str,
        request: URLRequest,
    ) -> (
        ResourceLoader,
        Rc<dom::persistent_document::DOMImageResourceContent>,
    ) {
        self.StartImageRequestWithReload(source, request, false)
    }
    fn StartImageRequestWithReload(
        &self,
        source: &str,
        request: URLRequest,
        forced_reload: bool,
    ) -> (
        ResourceLoader,
        Rc<dom::persistent_document::DOMImageResourceContent>,
    ) {
        self.StartImageRequestWithReloadAndPolicy(
            source,
            request,
            forced_reload,
            loader::fetch::ResourceLoadEventPolicy::Regular,
        )
    }
    fn StartImageRequestWithReloadAndPolicy(
        &self,
        source: &str,
        request: URLRequest,
        forced_reload: bool,
        policy: loader::fetch::ResourceLoadEventPolicy,
    ) -> (
        ResourceLoader,
        Rc<dom::persistent_document::DOMImageResourceContent>,
    ) {
        self.image_request_urls.borrow_mut().insert(
            source.to_owned(),
            Rc::new(ImageResourceRequestFacts {
                url: url::Url::parse(&request.url).ok().map(Rc::new),
                is_automatic_upgrade: request.is_automatic_upgrade,
                response: None,
            }),
        );
        let content = self.ImageContentForRequest(source, &request);
        content.StartDeferred();
        let resource = if forced_reload && !self.allow_stale_resources.get() {
            self.engine.ReloadImageWithLoadEventPolicy(request, policy)
        } else {
            self.engine.StartWithLoadEventPolicy(request, policy)
        };
        if let Some(info) = resource.MediaResourceInfo() {
            content.SetResourceInfo(info);
        }
        (resource, content)
    }
    pub fn BaseURL(&self) -> String {
        self.base_url.borrow().AsStr().to_owned()
    }
    fn IsLoadedImageSource(&self, source: &str) -> bool {
        let Ok(url) = ResolveUrl(&self.base_url.borrow(), source) else {
            return false;
        };
        self.engine.HasLoaded(URLRequest {
            url,
            destination: RequestDestination::kImage,
            ..Default::default()
        })
    }
    pub fn SetResponsiveImageSelector(&self, selector: Rc<ResponsiveImageSelector>) {
        *self.responsive_image_selector.borrow_mut() = Some(selector);
    }
    pub fn SetPreloadImageSelector(&self, selector: Rc<PreloadImageSelector>) {
        *self.preload_image_selector.borrow_mut() = Some(selector);
    }
    pub fn SetPreloadMediaMatcher(&self, matcher: Rc<dyn Fn(&str) -> bool>) {
        *self.preload_media_matcher.borrow_mut() = Some(matcher);
    }
    /// HTMLLinkElement's original media evaluation, using this loading owner's
    /// existing Style matcher and viewport, before the DOM transaction reenters JS.
    pub fn ProcessRenderBlockingDocumentMutations(&self, document: &Document) {
        self.ProcessLinkPreloadMutations(document);
        for request in document.TakeRenderBlockingDocumentMutations() {
            let matches = request
                .Media()
                .is_none_or(|media| self.PreloadMediaMatches(media));
            document.ApplyRenderBlockingDocumentMutation(request, matches);
        }
    }
    /// The main world's Modulator of this fetcher's Document, which
    /// `ModulePreloadIfNeeded` fetches into.
    pub fn SetModulator(&self, modulator: &Rc<crate::ModuleResources>) {
        *self.modulator.borrow_mut() = Some(Rc::downgrade(modulator));
    }
    /// PreloadHelper::ModulePreloadIfNeeded (preload_helper.cc), called from
    /// LinkLoader::LoadLink for every link transition, parser-inserted or
    /// script-inserted: `<link rel=modulepreload>` fetches its module into
    /// the module map (Modulator::FetchSingle). Only as="script" (or no
    /// `as`) is supported, as Chromium without ModulePreloadStyleJson; the
    /// link's load / error event is not dispatched yet.
    fn ModulePreloadIfNeeded(&self, document: &dom::Document, params: &dom::link_preload::LinkPreloadMutation) {
        if !params.active
            || !params
                .rel
                .split_ascii_whitespace()
                .any(|rel| rel.eq_ignore_ascii_case("modulepreload"))
        {
            return;
        }
        // preload_helper.cc: an empty or invalid href returns.
        let Some(url) = params.href.as_deref() else {
            return;
        };
        if !(params.as_.is_empty() || params.as_.eq_ignore_ascii_case("script")) {
            return;
        }
        // Preload only if media matches.
        if !params.media.is_empty() && !self.PreloadMediaMatches(&params.media) {
            return;
        }
        let Some(modulator) = self.modulator.borrow().as_ref().and_then(|m| m.upgrade()) else {
            return;
        };
        let Some(node) = document.FindNodeById(params.node) else { return };
        let options = crate::ScriptFetchOptions::ForElement(
            document, node, crate::ParserDisposition::ParserInserted,
        );
        modulator.StartModuleLoad(&options, url, &self.engine.Context().DocumentURL());
    }
    pub fn PreloadMediaMatches(&self, query: &str) -> bool {
        if query.trim().is_empty() {
            return true;
        }
        self.preload_media_matcher
            .borrow()
            .as_ref()
            .is_some_and(|matcher| matcher(query))
    }
    /// Select using the scanner's predicted base without borrowing the DOM:
    /// the authoritative parser may currently own its arena. Cache reuse must
    /// resolve against this same base as the eventual speculative request.
    pub fn SelectPreloadImage(
        &self,
        input: &ResponsiveImageInput,
        base_url_for_cache: &str,
    ) -> Option<dom::persistent_document::ResponsiveImageSelection> {
        let selector = self.preload_image_selector.borrow().clone()?;
        let is_loaded = |source: &str| {
            let Ok(url) = ResolveUrl(base_url_for_cache, source) else {
                return false;
            };
            self.engine.HasLoaded(URLRequest {
                url,
                destination: RequestDestination::kImage,
                ..Default::default()
            })
        };
        selector(input, &is_loaded)
    }
    /// The parser lends its authoritative arena while handling the element;
    /// selection therefore must not borrow DocumentResourceFetcher's DOM facade.
    pub fn SelectResponsiveImageInDocument(
        &self,
        document: &Document,
        node: usize,
    ) -> Option<dom::persistent_document::ResponsiveImageSelection> {
        if !document.Node(node).IsHTMLElement("img") {
            return None;
        }
        let Some(selector) = self.responsive_image_selector.borrow().clone() else {
            return document
                .Node(node)
                .FindAttribute("src")
                .filter(|attribute| !attribute.value.is_empty())
                .map(
                    |attribute| dom::persistent_document::ResponsiveImageSelection {
                        source: attribute.value.clone(),
                        density: None,
                    },
                );
        };
        let is_loaded = |source: &str| {
            document.ImageResourceFor(source).is_some() || self.IsLoadedImageSource(source)
        };
        selector(document, node, &is_loaded)
    }
    /// Run HTMLImageElement's responsive selector for one connected element.
    /// Parser/DOM mutation discovery calls this before starting the request so
    /// `currentSrc` and the queued URL are never temporarily pinned to `src`.
    pub fn UpdateResponsiveImageSelection(&self, node: usize) -> Option<String> {
        let selection = {
            let owner = self.document.borrow();
            if !owner.GetDocument().Node(node).IsHTMLElement("img") {
                return None;
            }
            self.SelectResponsiveImageInDocument(owner.GetDocument(), node)
        };
        let _changed = self
            .document
            .borrow_mut()
            .GetDocumentMut()
            .SetResponsiveImageSelection(node, selection.clone());
        selection.map(|selection| selection.source)
    }
    /// Page routes prepared rules through its resident CSSOM. The parser can
    /// lend its temporarily owned arena without re-borrowing the DOM facade.
    pub fn SetStyleSheetReceiver(&self, receive: Rc<dyn Fn(&mut Document, CSSStyleSheet)>) {
        *self.style_sheet_receiver.borrow_mut() = Some(receive);
    }

    fn CommitStyleSheet(&self, document: &mut Document, sheet: CSSStyleSheet) {
        if let Some(receive) = self.style_sheet_receiver.borrow().as_ref() {
            receive(document, sheet);
        } else {
            document.AppendStyleSheet(sheet);
        }
    }
    // cpp: browser/browser.cc:775-779
    pub fn SetDocumentURL(&self, url: String) {
        self.engine.Context().SetDocumentURL(url.clone());
        let mut owner = self.document.borrow_mut();
        owner.GetDocumentMut().SetDocumentURL(url);
        self.ConsumeBaseURLChanges(owner.GetDocumentMut());
    }
    pub fn SetBaseURL(&self, base: Rc<dom::document_base_url::DocumentURLValue>) {
        *self.base_url.borrow_mut() = base;
    }
    pub fn ConsumeBaseURLChanges(&self, document: &mut Document) {
        for change in document.TakeBaseURLChanges() {
            self.SetBaseURL(change.value);
        }
    }
    pub fn SynchronizeDocumentBaseURL(&self) {
        self.ConsumeBaseURLChanges(self.document.borrow_mut().GetDocumentMut());
    }
    /// Complete against the same retained resource/base URL owner, never a
    /// second DOM base-element scan or a parser in the hit-test adapter.
    pub fn CompleteURL(&self, value: &str) -> Option<url::Url> {
        self.base_url.borrow().CompleteURL(value)
    }
    // cpp: browser/browser.cc:766-772
    pub fn AddInitialImage(
        &self,
        source: String,
        image: PaintImage,
        client: &mut dyn DocumentResourceFetcherClient,
    ) {
        self.loaded_image_sources
            .borrow_mut()
            .insert(source.clone());
        let url = self
            .CompleteURL(&source)
            .map_or_else(|| source.clone(), |url| url.to_string());
        let content = self.ImageContentForRequest(
            &source,
            &URLRequest {
                url,
                destination: RequestDestination::kImage,
                ..Default::default()
            },
        );
        self.CommitImage(source, image, Some(content), client);
    }
    // cpp: browser/browser.cc:1046-1067
    fn CommitImage(
        &self,
        source: String,
        image: PaintImage,
        content: Option<Rc<dom::persistent_document::DOMImageResourceContent>>,
        client: &mut dyn DocumentResourceFetcherClient,
    ) {
        if !self.image_request_urls.borrow().contains_key(&source) {
            self.image_request_urls.borrow_mut().insert(
                source.clone(),
                Rc::new(ImageResourceRequestFacts {
                    url: self.CompleteURL(&source).map(Rc::new),
                    is_automatic_upgrade: false,
                    response: None,
                }),
            );
        }
        self.engine.Context().ObserveImageId(image.id);
        let invalidation = dom::image_resource::ImageNotifyFinished(
            &mut self.document.borrow_mut(),
            &mut self.images.borrow_mut(),
            source,
            image,
            content,
        );
        client.Host().InvalidateLifecycle(invalidation);
    }
    /// ImageResourceContent::Changed for an SVGImage animation frame
    /// (image_resource_content.cc:654-658): the content owner takes the frame,
    /// then the paint observer is told.
    fn DocumentImageFrameChanged(
        &self,
        source: &str,
        frame: Arc<image_resource::DocumentImageFrame>,
        client: &mut dyn DocumentResourceFetcherClient,
    ) {
        let invalidation = dom::image_resource::UpdateImageFrame(
            &self.document.borrow(),
            &mut self.images.borrow_mut(),
            source,
            &frame,
        );
        client.Host().DocumentImageFrameChanged(frame);
        client.Host().InvalidateLifecycle(invalidation);
    }
    /// ImageResourceContent::UpdateImage with a new SVGImage intrinsic size
    /// (image_resource_content.cc:485-603).
    fn DocumentImageSizeChanged(
        &self,
        source: &str,
        resource_id: image_resource::ImageId,
        revision: u64,
        size: image_resource::IntrinsicSize,
        client: &mut dyn DocumentResourceFetcherClient,
    ) {
        let invalidation = dom::image_resource::ImageSizeChanged(
            &mut self.document.borrow_mut(),
            &mut self.images.borrow_mut(),
            source,
            resource_id,
            revision,
            size,
        );
        client.Host().InvalidateLifecycle(invalidation);
    }
    // cpp: browser/browser.cc:1081-1102
    /// The sheet joins the document's style sheets; as
    /// StyleEngine::SetNeedsActiveStyleUpdate (core/css/style_engine.cc) the
    /// active sheet set, its @font-face rules and its image references are
    /// stale until the next style update.
    pub fn AddParsedStyleSheet(
        &self,
        sheet: CSSStyleSheet,
        base: &str,
    ) -> io::Result<LifecycleInvalidation> {
        self.AddParsedStyleSheetToDocument(self.document.borrow_mut().GetDocumentMut(), sheet, base)?;
        Ok(LifecycleInvalidation::STYLE_AND_RESOURCES)
    }

    /// Commit a connected `<style>` immediately when it has no imports, or
    /// retain that exact parsed owner until its original `@import` rules have
    /// their child contents attached.
    pub fn AddParsedStyleSheetWithImports(
        &self,
        sheet: CSSStyleSheet,
        base: &str,
    ) -> io::Result<bool> {
        let imports = self.StartStyleSheetImports(&sheet, base)?;
        if imports.is_empty() {
            self.AddParsedStyleSheet(sheet, base)?;
            return Ok(true);
        }
        // StyleElement::CreateSheet: element.sheet exists at once; its
        // @import children load into it and StyleEngine keeps it pending.
        self.AddLoadingStyleSheetToDocument(self.document.borrow_mut().GetDocumentMut(), &sheet, base)?;
        self.pending_style_sheets
            .borrow_mut()
            .push(PendingStyleSheet {
                owner_node_id: sheet.owner_node_id,
                signature: Rc::from(""),
                url: base.to_owned(),
                resource: None,
                base: base.to_owned(),
                sheet: Some(sheet),
                imports,
                load_failed: false,
                alternate: false,
                title: String::new(),
                media: String::new(),
            });
        Ok(false)
    }

    // The parser temporarily owns the same arena; use its borrow directly.
    // Re-borrowing DOM here would target the swapped-out document.
    pub fn AddParsedStyleSheetToDocument(
        &self,
        d: &mut Document,
        mut sheet: CSSStyleSheet,
        base: &str,
    ) -> io::Result<()> {
        // The owner's sheet was committed while its @import children loaded
        // (AddLoadingStyleSheetToDocument). It is replaced by the loaded one
        // only while it is still that sheet: a CSSOM rule mutation or a new
        // owner sheet in the meantime is the owner's sheet now.
        let loaded_from_committed = self
            .loading_style_sheets
            .borrow()
            .get(&sheet.owner_node_id)
            .is_some_and(|entry| entry.parsed_identity == sheet.Identity());
        let committed = if loaded_from_committed {
            self.loading_style_sheets.borrow_mut().remove(&sheet.owner_node_id)
        } else {
            None
        };
        if let Some(committed) = committed {
            let current = d
                .StyleSheets(None)
                .iter()
                .find(|current| current.owner_node_id == sheet.owner_node_id)
                .map(|current| (current.Identity(), current.Revision()));
            if current != Some(committed.committed) {
                return Ok(());
            }
        }
        // cpp: core/html/link_style.cc:52-63. A parser-owned response
        // can arrive after the owner has left the connected document.
        if Self::RemovedStyleSheetOwner(d, sheet.owner_node_id) {
            return Ok(());
        }
        Self::SetLinkMedia(d, &mut sheet);
        sheet.loading = false;
        let detached = d
            .FindNodeById(sheet.owner_node_id)
            .is_some_and(|i| d.Node(i).OwnerDocumentNode() != Some(d.RootHandle()));
        if detached {
            self.CommitStyleSheet(d, sheet);
            return Ok(());
        }
        if CSS_REGISTRY.Contains(CSSModule::Fonts) && d.StyleSheetCanBeActivated(&sheet) {
            let previous_count = self.FontContext().pending_fonts.borrow().len();
            // RuleSet order: @import children's faces precede the sheet's own.
            for import in style::CSSStyleSheetImportRequests(&sheet) {
                for rule in &import.ImportedFontFaces() {
                    self.QueueCompiledFontFaceInDocument(rule, base, d)?;
                }
            }
            for rule in sheet.font_faces.iter() {
                self.QueueCompiledFontFaceInDocument(rule, base, d)?;
            }
            // A DOM style insertion can synchronously force layout before the
            // next loader poll. Publish descriptors once for this sheet while
            // we still hold its Document. Font requests remain demand-driven.
            if self.FontContext().pending_fonts.borrow().len() != previous_count {
                self.RegisterDocumentFontFaces(&d.FontLoading().FontFaceSet());
            }
        }
        crate::ResolveCSSStyleSheetURLs(&mut sheet, base)?;
        self.CommitStyleSheet(d, sheet);
        Ok(())
    }

    /// LinkStyle::NotifyFinished reads owner_->Media() at completion.
    /// The attribute can change during the request or its @import loads.
    fn SetLinkMedia(document: &Document, sheet: &mut CSSStyleSheet) {
        if let Some(i) = document.FindNodeById(sheet.owner_node_id) {
            let owner = document.Node(i);
            if owner.IsHTMLElement("link") {
                sheet.SetMediaQueries(owner.FindAttribute("media").map_or("", |a| a.value.as_str()));
            }
        }
    }

    fn RemovedStyleSheetOwner(document: &Document, owner: u64) -> bool {
        owner != 0 && document.FindNodeById(owner).is_some_and(|index| {
            let node = document.Node(index);
            node.OwnerDocumentNode() == Some(document.RootHandle())
                && (node.IsHTMLElement("link") || node.IsStyleElement())
                && !document.IsConnectedToDocument(index)
        })
    }

    /// StyleElement::ProcessStyleSheet / CreateSheet and
    /// LinkStyle::NotifyFinished create the owner's CSSStyleSheet at once,
    /// so `element.sheet` and `document.styleSheets` see it, while its
    /// @import children still load (CSSImportRule::styleSheet stays null
    /// until each loads). The sheet is committed as loading
    /// (CSSStyleSheet::IsLoading): StyleEngine keeps it pending, not
    /// active, until AddParsedStyleSheetToDocument commits the loaded sheet,
    /// so when it applies to style and blocks rendering does not change.
    pub fn AddLoadingStyleSheetToDocument(
        &self,
        d: &mut Document,
        sheet: &CSSStyleSheet,
        base: &str,
    ) -> io::Result<()> {
        if sheet.owner_node_id == 0 || Self::RemovedStyleSheetOwner(d, sheet.owner_node_id) {
            return Ok(());
        }
        let mut loading = sheet.clone();
        Self::SetLinkMedia(d, &mut loading);
        loading.loading = true;
        crate::ResolveCSSStyleSheetURLs(&mut loading, base)?;
        self.CommitStyleSheet(d, loading);
        let committed = d
            .StyleSheets(None)
            .iter()
            .find(|current| current.owner_node_id == sheet.owner_node_id && current.loading)
            .map(|current| (current.Identity(), current.Revision()));
        if let Some(committed) = committed {
            self.loading_style_sheets.borrow_mut().insert(
                sheet.owner_node_id,
                LoadingStyleSheet {
                    parsed_identity: sheet.Identity(),
                    committed,
                },
            );
        }
        Ok(())
    }

    pub fn OwnsDocument(&self, document: &Rc<RefCell<DOM>>) -> bool {
        Rc::ptr_eq(&self.document, document)
    }

    /// Discover stylesheet links created or changed after the HTML parser's
    /// insertion callback. Blink gives every connected HTMLLinkElement a
    /// LinkStyle loader; the document-wide lifecycle walk here is the Rust
    /// ownership equivalent and deliberately shares ResourceFetcher with the
    /// parser so URL requests remain coalesced.
    pub fn QueueReferencedStyleSheets(&self) -> io::Result<usize> {
        self.QueueStyleSheetCandidates(None)
    }
    pub fn QueueStyleSheetForNode(&self, node_id: u64) -> io::Result<usize> {
        self.QueueStyleSheetCandidates(Some(node_id))
    }
    fn QueueStyleSheetCandidates(&self, candidate: Option<u64>) -> io::Result<usize> {
        struct Request {
            owner_node_id: u64,
            signature: Rc<str>,
            href: String,
            referrer_policy: Option<ReferrerPolicy>,
            alternate: bool,
            title: String,
            media: String,
        }

        let mut requests = Vec::new();
        {
            let mut owner = self.document.borrow_mut();
            let document = owner.GetDocumentMut();
            let candidates = if let Some(id) = candidate {
                let Some(node) = document.FindNodeById(id) else {
                    return Ok(0);
                };
                node..node + 1
            } else {
                0..document.NodeCount()
            };
            for i in candidates {
                if !document.IsConnectedToDocument(i) {
                    continue;
                }
                let node = document.Node(i);
                if !node.IsHTMLElement("link") {
                    continue;
                }
                let id = node.Id();
                let attr = |name| node.FindAttribute(name).map_or("", |a| a.value.as_str());
                let disabled = node.FindAttribute("disabled").is_some();
                let disposition =
                    html_parser::link_style::ClassifyStyleSheetLink(attr("rel"), attr("type"), disabled);
                let signature = crate::LinkStyleSignature(node);
                let previous = document.StyleState().link_style_requests.get(&id);
                if previous.map(Rc::as_ref) == Some(signature.as_str()) {
                    continue;
                }
                if !disposition.is_style_sheet || disabled || attr("href").is_empty() {
                    // LinkStyle::SetDisabledState / Process (link_style.cc:
                    // 245-257,376-393). Release a completed sheet before a
                    // subsequent enable starts parsing its replacement.
                    document.ClearLinkStyleSheet(id);
                    document.StyleStateMut().link_style_requests.insert(id, signature.into());
                    continue;
                }
                // Parser-owned links have already completed before Page's
                // ordinary discovery pass. Seed their signature without
                // issuing a second request; ResourceFetcher coalescing alone
                // would not avoid a second CSS parse and owner replacement.
                if previous.is_none()
                    && document.StyleSheets(None).iter().any(|sheet| sheet.owner_node_id == id)
                {
                    document.StyleStateMut().link_style_requests.insert(id, signature.into());
                    continue;
                }
                requests.push(Request {
                    owner_node_id: node.Id(),
                    signature: signature.into(),
                    href: attr("href").to_owned(),
                    referrer_policy: ReferrerPolicy::FromString(attr("referrerpolicy")),
                    alternate: disposition.alternate,
                    title: attr("title").to_owned(),
                    media: attr("media").to_owned(),
                });
            }
        }
        let current_url = self.engine.Context().DocumentURL();
        let base_url = self.base_url.borrow().clone();
        let mut queued = 0;
        for request in requests {
            // LinkStyle::LoadStylesheetIfNeeded (link_style.cc:259-265)
            // ignores invalid hrefs. They also supersede any pending request.
            let Ok(url) = ResolveUrl(&base_url, &request.href) else {
                let mut owner = self.document.borrow_mut();
                let document = owner.GetDocumentMut();
                document.ClearLinkStyleSheet(request.owner_node_id);
                document.StyleStateMut().link_style_requests
                    .insert(request.owner_node_id, request.signature);
                continue;
            };
            let resource = {
                let owner = self.document.borrow();
                let document = owner.GetDocument();
                let Some(node) = document.FindNodeById(request.owner_node_id) else {
                    continue;
                };
                self.FetchLinkedStyleSheet(document, document.Node(node), URLRequest {
                    url: url.clone(),
                    referrer: current_url.clone(),
                    referrer_policy: request.referrer_policy,
                    destination: RequestDestination::kStyleSheet,
                    ..Default::default()
                })
            };
            self.document.borrow_mut().GetDocumentMut().StyleStateMut()
                .link_style_requests.insert(request.owner_node_id, request.signature.clone());
            self.pending_style_sheets
                .borrow_mut()
                .push(PendingStyleSheet {
                    owner_node_id: request.owner_node_id,
                    signature: request.signature,
                    url,
                    resource: Some(resource),
                    base: String::new(),
                    sheet: None,
                    imports: Vec::new(),
                    load_failed: false,
                    alternate: request.alternate,
                    title: request.title,
                    media: request.media,
                });
            queued += 1;
        }
        Ok(queued)
    }

    pub fn HasPendingStyleSheets(&self) -> bool {
        !self.pending_style_sheets.borrow().is_empty()
    }

    fn StartStyleSheetImports(
        &self,
        sheet: &CSSStyleSheet,
        base: &str,
    ) -> io::Result<Vec<PendingStyleSheetImport>> {
        let referrer = self.engine.Context().DocumentURL();
        style::CSSStyleSheetImportRequests(sheet)
            .into_iter()
            .map(|request| {
                let url = ResolveUrl(base, request.Href())?;
                let resource = self.engine.Start(URLRequest {
                    url: url.clone(),
                    referrer: referrer.clone(),
                    destination: RequestDestination::kStyleSheet,
                    ..Default::default()
                });
                Ok(PendingStyleSheetImport {
                    request,
                    url,
                    resource,
                })
            })
            .collect()
    }

    pub fn StartStyleSheetImportLoad(
        &self,
        sheet: &CSSStyleSheet,
        base: &str,
    ) -> io::Result<StyleSheetImportLoad> {
        Ok(StyleSheetImportLoad {
            failed: false,
            imports: self.StartStyleSheetImports(sheet, base)?,
        })
    }

    /// Advance ready `@import` resources without blocking the parser task.
    /// Newly discovered imports are appended to this same load owner.
    pub fn PollStyleSheetImportLoad(
        &self,
        load: &mut StyleSheetImportLoad,
    ) -> StyleSheetImportPoll {
        let mut failures = Vec::new();
        let ready = load
            .imports
            .iter_mut()
            .position(|import| import.resource.Poll());
        if let Some(position) = ready {
            let mut import = load.imports.swap_remove(position);
            let result = RequireResponse(import.resource.TakeResult()).and_then(|response| {
                let base = if response.final_url.is_empty() {
                    import.url.clone()
                } else {
                    response.final_url.clone()
                };
                let css = DecodeText(&response)?;
                let sheet = self.ParseStyleSheet(&css, &base);
                if !import.request.Attach(&sheet) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "@import child lost its translated stylesheet owner",
                    ));
                }
                self.StartStyleSheetImports(&sheet, &base)
            });
            match result {
                Ok(imports) => load.imports.extend(imports),
                Err(error) => failures.push(StyleSheetImportFailure {
                    url: import.url,
                    error: error.to_string(),
                }),
            }
        }
        load.failed |= !failures.is_empty();
        StyleSheetImportPoll {
            complete: load.imports.is_empty(),
            failures,
        }
    }

    pub fn PollPendingStyleSheetsWithBudget(
        &self,
        client: &mut dyn DocumentResourceFetcherClient,
        max_completions: usize,
    ) -> usize {
        if max_completions == 0 {
            return 0;
        }
        let count = self.pending_style_sheets.borrow().len();
        let mut completed = 0;
        for _ in 0..count {
            let mut pending = self
                .pending_style_sheets
                .borrow_mut()
                .pop()
                .expect("stylesheet count changed during poll");
            // LinkStyle::OwnerRemoved invalidates the old load, including
            // pending @imports. Reconnecting the same URL gets a new owner
            // request even if its attribute signature is byte-for-byte equal.
            let current = {
                let owner = self.document.borrow();
                let document = owner.GetDocument();
                if pending.signature.is_empty() {
                    !Self::RemovedStyleSheetOwner(document, pending.owner_node_id)
                } else {
                    document.StyleState().link_style_requests.get(&pending.owner_node_id)
                        .is_some_and(|request| Rc::ptr_eq(request, &pending.signature))
                }
            };
            if !current {
                if let Some(sheet) = &pending.sheet {
                    self.loading_style_sheets.borrow_mut().retain(|&id, entry| {
                        id != pending.owner_node_id || entry.parsed_identity != sheet.Identity()
                    });
                }
                continue;
            }
            if completed >= max_completions {
                self.pending_style_sheets.borrow_mut().insert(0, pending);
                continue;
            }

            if pending.sheet.is_none() {
                let ready = pending.resource.as_mut().is_some_and(ResourceLoader::Poll);
                if !ready {
                    self.pending_style_sheets.borrow_mut().insert(0, pending);
                    continue;
                }
                completed += 1;
                let result = RequireResponse(
                    pending
                        .resource
                        .as_mut()
                        .expect("ready stylesheet resource exists")
                        .TakeResult(),
                )
                .and_then(|response| {
                    let base = if response.final_url.is_empty() {
                        pending.url.clone()
                    } else {
                        response.final_url.clone()
                    };
                    let css = DecodeText(&response)?;
                    let sheet = self.ParseStyleSheet(&css, &base);
                    let imports = self.StartStyleSheetImports(&sheet, &base)?;
                    Ok((sheet, base, imports))
                });
                pending.resource = None;
                match result {
                    Ok((sheet, base, imports)) => {
                        if !imports.is_empty() {
                            // LinkStyle::NotifyFinished -> SetCSSStyleSheet:
                            // link.sheet exists while its @import children
                            // load.
                            let mut loading = sheet.clone();
                            loading.SetLinkMetadata(
                                pending.owner_node_id,
                                pending.alternate,
                                false,
                                pending.title.clone(),
                                pending.media.clone(),
                            );
                            if let Err(error) = self.AddLoadingStyleSheetToDocument(
                                self.document.borrow_mut().GetDocumentMut(),
                                &loading,
                                &base,
                            ) {
                                client.Host().DidFailResource(&pending.url, &error.to_string());
                            }
                        }
                        pending.sheet = Some(sheet);
                        pending.base = base;
                        pending.imports = imports;
                    }
                    Err(error) => {
                        // LinkStyle::NotifyFinished (link_style.cc:116-134):
                        // resource errors expose an empty sheet. Keep the
                        // request registered until the owner actually changes.
                        client.Host().DidFailResource(&pending.url, &error.to_string());
                        pending.sheet = Some(self.ParseStyleSheet("", &pending.url));
                        pending.base = pending.url.clone();
                        pending.load_failed = true;
                    }
                }
            } else if let Some(position) = pending
                .imports
                .iter_mut()
                .position(|import| import.resource.Poll())
            {
                completed += 1;
                let mut import = pending.imports.swap_remove(position);
                let result = RequireResponse(import.resource.TakeResult()).and_then(|response| {
                    let base = if response.final_url.is_empty() {
                        import.url.clone()
                    } else {
                        response.final_url.clone()
                    };
                    let css = DecodeText(&response)?;
                    let sheet = self.ParseStyleSheet(&css, &base);
                    if !import.request.Attach(&sheet) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "@import child lost its translated stylesheet owner",
                        ));
                    }
                    let imports = self.StartStyleSheetImports(&sheet, &base)?;
                    Ok(imports)
                });
                match result {
                    Ok(imports) => pending.imports.extend(imports),
                    Err(error) => {
                        pending.load_failed = true;
                        client
                            .Host()
                            .DidFailResource(&import.url, &error.to_string());
                    }
                }
            }

            if pending.sheet.is_some() && pending.imports.is_empty() {
                let mut sheet = pending.sheet.take().expect("checked stylesheet owner");
                sheet.SetLinkMetadata(
                    pending.owner_node_id,
                    pending.alternate,
                    false,
                    pending.title.clone(),
                    pending.media.clone(),
                );
                let loaded = !pending.load_failed;
                match self.AddParsedStyleSheet(sheet, &pending.base) {
                    Ok(_) => {
                        if client.HasJavaScript() && !pending.signature.is_empty() {
                            let event = crate::LinkStyleEvent::new(
                                self.document.borrow().GetDocument(),
                                pending.owner_node_id,
                                pending.signature,
                                loaded,
                            );
                            client.DispatchStyleSheetEvent(event);
                        }
                    }
                    Err(error) => {
                        client
                            .Host()
                            .DidFailResource(&pending.url, &error.to_string());
                    }
                }
            } else {
                self.pending_style_sheets.borrow_mut().insert(0, pending);
            }
        }
        completed
    }

    pub fn LoadPendingStyleSheets(&self, client: &mut dyn DocumentResourceFetcherClient) {
        while self.HasPendingStyleSheets() {
            if self.PollPendingStyleSheetsWithBudget(client, usize::MAX) == 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
    // cpp: browser/browser.cc:1130-1172
    pub fn QueueFontFace(&self, rule: &CSSFontFaceRule, base: &str) -> io::Result<()> {
        if !CSS_REGISTRY.Contains(CSSModule::Fonts) {
            return Ok(());
        }
        self.QueueCompiledFontFace(rule, base)
    }
    // Register immutable face descriptors with FontEngine before LayoutText
    // and shaping report actual text demand. Keep dormant definitions resident
    // so later text/style mutations can activate them without another sheet.
    // cpp: core/css/font_face_set_document.cc; core/css/css_font_selector.cc
    pub fn PrepareFontFaces(&self) {
        if !WEB_FONT_RESOURCES {
            return;
        }
        self.RegisterDocumentFontFaces(&self.FontLoadingDocument().FontFaceSet());
    }
    fn RegisterDocumentFontFaces(&self, set: &dom::font_loading::FontFaceSet) {
        let faces = self.FontContext().pending_fonts.borrow();
        let metadata = faces
            .iter()
            .enumerate()
            .filter(|(_, face)| set.Has(&face.owner))
            .map(|(index, face)| font_engine::system::WebFontFace {
                rule_id: index as u64,
                family: face.metadata.family.clone(),
                weight: face.metadata.weight,
                italic: face.metadata.italic,
                unicode_ranges: face.metadata.unicode_ranges.clone(),
                loaded: face.owner.LoadStatus() == dom::font_loading::FontFaceLoadStatus::Loaded,
                failed: face.owner.LoadStatus() == dom::font_loading::FontFaceLoadStatus::Error,
            })
            .collect();
        self.font_queries
            .borrow_mut()
            .get_or_insert_with(Default::default)
            .RegisterWebFonts(metadata);
    }
    // cpp: browser/browser.cc:1198-1208
    pub fn StartPendingFonts(&self) {
        if !WEB_FONT_RESOURCES {
            return;
        }
        self.PrepareFontFaces();
        if let Some(queries) = &*self.font_queries.borrow() {
            let requested = queries.DrainWebFontRequests();
            if std::env::var_os("RECHROM_TRACE_FONT_BINDING").is_some() && !requested.is_empty() {
                eprintln!("FONT_FACE_DEMAND ids={requested:?}");
            }
            let mut faces = self.FontContext().pending_fonts.borrow_mut();
            for id in requested {
                if let Some(face) = faces.get_mut(id as usize) {
                    face.selected = true;
                }
            }
        }
        let count = self.FontContext().pending_fonts.borrow().len();
        for index in 0..count {
            self.StartFontAt(index);
        }
    }
    // cpp: browser/browser.cc:1247-1258
    pub fn QueueImage(&self, source: &str, resolved: Option<&str>) -> io::Result<()> {
        self.QueueImageWithLoadBlocking(source, resolved, true)
    }

    /// Chromium's ImageLoader neither starts a deferred lazy image immediately
    /// nor holds the document load event for it. Keep the request dormant
    /// until it approaches the viewport. An eager consumer of the same
    /// source promotes it immediately without creating a duplicate request.
    pub fn QueueImageWithLoadBlocking(
        &self,
        source: &str,
        resolved: Option<&str>,
        blocks_load: bool,
    ) -> io::Result<()> {
        self.QueueImageWithPolicy(source, resolved, blocks_load, None)
    }

    /// Keep the element's explicit policy through deferred admission so the
    /// authoritative request can coalesce with the scanner's same image.
    pub fn QueueImageWithPolicy(
        &self,
        source: &str,
        resolved: Option<&str>,
        blocks_load: bool,
        referrer_policy: Option<ReferrerPolicy>,
    ) -> io::Result<()> {
        let url = match resolved {
            Some(url) => url.into(),
            None => ResolveUrl(&self.base_url.borrow(), source)?,
        };
        if !self.loaded_image_sources.borrow_mut().insert(source.into()) {
            if blocks_load {
                if let Some(image) = self
                    .pending_images
                    .borrow_mut()
                    .iter_mut()
                    .find(|image| image.source == source)
                {
                    image.blocks_load = true;
                    return Ok(());
                }
                let deferred = self
                    .deferred_images
                    .borrow()
                    .iter()
                    .position(|image| image.source == source);
                if let Some(index) = deferred {
                    let image = self.deferred_images.borrow_mut().remove(index);
                    let (resource, content) = self.StartImageRequest(&image.source, image.request);
                    self.pending_images.borrow_mut().push(PendingImage {
                        source: image.source,
                        url: image.url,
                        resource,
                        content,
                        decode: None,
                        response_mime_type: None,
                        is_cors_same_origin: None,
                        content_dpr: None,
                        blocks_load: true,
                    });
                }
            }
            return Ok(());
        }
        // CSSImageValue::CacheImage uses the document fetch context too.
        // Keep the authored source as the paint key, but retain the prepared
        // request (including automatic HTTPS upgrade) across deferral.
        let Some(request) = self.PrepareDocumentImageRequest(url, referrer_policy) else {
            return Ok(());
        };
        let url = request.url.clone();
        if !blocks_load {
            self.deferred_images.borrow_mut().push(DeferredImage {
                request,
                source: source.into(),
                url,
            });
            return Ok(());
        }
        let (resource, content) = self.StartImageRequest(source, request);
        self.pending_images.borrow_mut().push(PendingImage {
            source: source.into(),
            url,
            resource,
            content,
            decode: None,
            response_mime_type: None,
            is_cors_same_origin: None,
            content_dpr: None,
            blocks_load,
        });
        Ok(())
    }

    /// Start deferred style dependencies and raise the priority of visible
    /// requests. A request keeps the boost after its owner scrolls away
    /// (resource_fetcher.cc:3018-3028).
    pub fn StartDeferredImageSources(&self, sources: &HashSet<String>) -> (usize, usize) {
        if sources.is_empty() {
            return (0, 0);
        }
        let mut promoted = Vec::new();
        {
            let mut deferred = self.deferred_images.borrow_mut();
            let mut index = 0;
            while index < deferred.len() {
                if sources.contains(&deferred[index].source)
                    && !deferred[index].request.fetch.as_ref()
                        .is_some_and(|fetch| fetch.mode == loader::network::FetchMode::Cors)
                {
                    promoted.push(deferred.remove(index));
                } else {
                    index += 1;
                }
            }
        }
        let count = promoted.len();
        let mut prioritized = 0;
        for image in self.pending_images.borrow_mut().iter_mut() {
            if sources.contains(&image.source) && !image.content.CORSEnabled() && image.BoostPriority() {
                prioritized += 1;
            }
        }
        for image in promoted {
            let (resource, content) = self.StartImageRequest(&image.source, image.request);
            let mut pending = PendingImage {
                source: image.source,
                url: image.url,
                resource,
                content,
                decode: None,
                response_mime_type: None,
                is_cors_same_origin: None,
                content_dpr: None,
                blocks_load: false,
            };
            pending.BoostPriority();
            self.pending_images.borrow_mut().push(pending);
        }
        // A transport wake identifies that some resource progressed, while
        // this fetcher owns the pending-image collection and polls it with a
        // bounded completion budget. Keep the current viewport at the front
        // so unrelated offscreen/cache completions cannot consume every wake
        // before a just-promoted visible image is observed. Stable ordering
        // preserves completion/event order within each visibility class.
        self.pending_images
            .borrow_mut()
            .stable_sort_by_key(|image| image.content.CORSEnabled() || !sources.contains(&image.source));
        (count, prioritized)
    }

    /// Ensure every currently visible image dependency has a request, then
    /// raise queued work above ordinary offscreen transfers. Style resolution
    /// normally admits CSS images before Layout, but a newly attached or
    /// incrementally styled owner can become visible in the frame which first
    /// exposes its dependency. The visibility transaction is therefore also a
    /// lossless admission fallback, not only a lazy-image promotion pass.
    pub fn StartVisibleImageSources(
        &self,
        sources: &HashSet<String>,
    ) -> io::Result<(usize, usize)> {
        for source in sources {
            if !self.loaded_image_sources.borrow().contains(source) {
                // Visibility discovery happens after the document's load
                // accounting snapshot. Admit a missing request without
                // retroactively holding the load event, then promote it below.
                self.QueueImageWithPolicy(source, None, false, None)?;
            }
        }
        Ok(self.StartDeferredImageSources(sources))
    }
    // cpp: browser/browser.cc:1260-1291
    fn BeginImageResult(
        &self,
        image: &mut PendingImage,
        result: ResourceLoadResult,
    ) -> io::Result<loader::fetch::decode::ImageDecodeJob> {
        let Some(response) = result.response else {
            return Err(io::Error::other(result.error));
        };
        image.response_mime_type = Some(response.mime_type.clone());
        let encoded_data = self.engine.Context().RetainEncodedImage(response.body);
        image
            .content
            .SetEncodedResource(encoded_data.clone(), response.content_disposition.clone());
        self.RetainImageResponseURL(
            &image.source,
            &response.final_url,
            encoded_data.clone(),
            response.mime_type.clone(),
            response.content_disposition.clone(),
        );
        image.is_cors_same_origin = Some(
            image.content.CORSEnabled()
                || self.engine.Context().IsSameOriginWithDocument(&response.final_url),
        );
        image.content_dpr = response.content_dpr;
        ImageResultBoundary(|| {
            let mut container =
                ContainerKey::new(0, 0, 1.0, self.device_pixel_ratio.get());
            container.view_specification = SVGImageViewSpecification(&image.source).to_owned();
            self.engine.Context()
                .BeginImageDecode(encoded_data, &response.mime_type, &container)
        })
    }
    fn ApplyImageResult(
        &self,
        image: PendingImage,
        result: io::Result<DecodedImageResource>,
        client: &mut dyn DocumentResourceFetcherClient,
    ) {
        // An SVGImage the decode created but this commit rejects is cleared
        // with its content (UpdateImage's kShouldDecodeError -> ClearImage,
        // image_resource_content.cc:414-420,553-554).
        let created_document_image = match &result {
            Ok(DecodedImageResource::Document { resource_id, .. }) => Some(*resource_id),
            _ => None,
        };
        let decoded = ImageResultBoundary(|| -> io::Result<_> {
            let decoded_resource = result?;
            let mime_type = image.response_mime_type.as_deref().ok_or_else(|| {
                io::Error::other("image transport did not publish its response classification")
            })?;
            // Source: platform/graphics/image.h is_multipart_; image.cc:357.
            let is_multipart = mime_type
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("multipart/x-mixed-replace");
            let is_cors_same_origin = image.is_cors_same_origin.ok_or_else(|| {
                io::Error::other("image transport did not publish its origin provenance")
            })?;
            let (id, decoded, document_image) = match decoded_resource {
                DecodedImageResource::Document { resource_id, frame } => {
                    // SVGImage::FilenameExtension is source "svg"; network
                    // response size is retained on the same resource info.
                    image.content.SetDecodedMediaFacts(
                        Some("svg"),
                        image.content.EncodedResourceDataSize(),
                        frame.animation_info.animation_type
                            == image_resource::PaintImageAnimationType::Animated,
                        frame.completion_state == image_resource::PaintImageCompletionState::Done,
                    );
                    let paint_image = PaintImage {
                        id: resource_id,
                        paint_image_id: image_resource::PaintImageId::allocate(),
                        compositor_metadata: Ok(image_resource::PaintImageMetadata {
                            animation: image_resource::PaintImageAnimationMetadata::Known(
                                frame.animation_info,
                            ),
                            completion_state: frame.completion_state,
                            is_multipart,
                        }),
                        revision: frame.revision,
                        width: frame.intrinsic_size.width,
                        height: frame.intrinsic_size.height,
                        content_dpr: image.content_dpr,
                        is_cors_same_origin,
                        document_container_key: Some(frame.container_key.clone()),
                        // SVGImage::GetNaturalDimensions travels with the
                        // image (ImageResourceContent::GetImage) to Layout's
                        // LayoutImageResource and Style's StyleFetchedImage.
                        content: PaintImageContent::Document(Arc::new(
                            DocumentPaintContent::new(
                                frame.container_key.clone(),
                                frame.record.clone(),
                            )
                            .with_natural_sizing(frame.natural_sizing),
                        )),
                        ..Default::default()
                    };
                    (resource_id, paint_image, true)
                }
                // Blink bitmap_image.cc:146-166,230-253. A complete
                // response can publish a generator before its first pixel read.
                DecodedImageResource::DeferredBitmap { resource_id, decoder } => {
                    let metadata = decoder.Metadata();
                    let encoded_data = decoder.Data().clone();
                    let animation = decoder.AnimationInfo();
                    let animation_frames = decoder.AnimationFrames();
                    let content = self.engine.Context().DeferredBitmapContent(decoder);
                    image.content.SetDecodedMediaFacts(
                        metadata.filename_extension,
                        encoded_data.len() as u64,
                        animation.should_animate(),
                        true,
                    );
                    let paint_image = PaintImage {
                        id: resource_id,
                        paint_image_id: image_resource::PaintImageId::allocate(),
                        compositor_metadata: Ok(image_resource::PaintImageMetadata {
                            animation: image_resource::PaintImageAnimationMetadata::Known(animation),
                            completion_state: image_resource::PaintImageCompletionState::Done,
                            is_multipart,
                        }),
                        revision: 1,
                        width: metadata.size.width,
                        height: metadata.size.height,
                        content_dpr: image.content_dpr,
                        is_cors_same_origin,
                        orientation: metadata.orientation,
                        alpha_type: metadata.alpha_type,
                        is_lazy_generated: true,
                        encoded_data: Some(encoded_data),
                        content,
                        animation_frames,
                        ..Default::default()
                    };
                    (resource_id, paint_image, false)
                }
                DecodedImageResource::Bitmap {
                    resource_id,
                    image: mut bitmap,
                    encoded_data,
                } => {
                    // BitmapImage retains a concrete decoder/frame owner for
                    // animated formats before it publishes a PaintImage. The
                    // decoded frame set below is that producer-owned value;
                    // formats which have not published their complete frame
                    // set remain recoverable resource errors at this boundary.
                    //
                    // Source: third_party/blink/renderer/platform/graphics/
                    // bitmap_image.cc:155-166; image.cc:217-234.
                    if let image_resource::PaintImageAnimationMetadata::Unavailable(error) =
                        &bitmap.animation
                    {
                        return Err(io::Error::new(io::ErrorKind::Unsupported, error.clone()));
                    }
                    let animated = matches!(&bitmap.animation, image_resource::PaintImageAnimationMetadata::Known(info) if info.animation_type == image_resource::PaintImageAnimationType::Animated);
                    image.content.SetDecodedMediaFacts(
                        bitmap.filename_extension,
                        encoded_data.len() as u64,
                        animated,
                        true,
                    );
                    let content =
                        self.engine.Context()
                            .BitmapContent(&mut bitmap, &encoded_data, mime_type)?;
                    let animation_frames = (!bitmap.animation_frames.is_empty()).then(|| {
                        Arc::new(
                            bitmap
                                .animation_frames
                                .into_iter()
                                .map(|frame| image_resource::PaintImageFrame {
                                    duration: frame.duration,
                                    pixels: Some(self.engine.Context().RetainImagePixels(frame.rgba8)),
                                })
                                .collect(),
                        )
                    });
                    (
                        resource_id,
                        PaintImage {
                            id: resource_id,
                            paint_image_id: image_resource::PaintImageId::allocate(),
                            // Source: platform/graphics/bitmap_image.cc:155-166.
                            // Only full-response successful decode reaches this
                            // point; incremental/partial image publication is a
                            // separate contract that this loader does not emit.
                            compositor_metadata: Ok(image_resource::PaintImageMetadata {
                                animation: bitmap.animation,
                                completion_state: image_resource::PaintImageCompletionState::Done,
                                is_multipart,
                            }),
                            revision: 1,
                            width: bitmap.width,
                            height: bitmap.height,
                            content_dpr: image.content_dpr,
                            is_cors_same_origin,
                            orientation: bitmap.orientation,
                            hot_spot: bitmap.hot_spot,
                            alpha_type: bitmap.alpha_type,
                            is_lazy_generated: true,
                            encoded_data: Some(encoded_data),
                            content,
                            animation_frames,
                            ..Default::default()
                        },
                        false,
                    )
                }
            };
            image
                .content
                .SetBitmapProvider(self.engine.Context().ImageBitmapProvider(id));
            // Source catches validation while committing the decoded image,
            // as well as decoder failures. Keep the consumed id and continue
            // loading other resources after a rejected image.
            let metadata = dom::ImageResourceMetadata {
                id: decoded.id,
                natural_width: decoded.width as f64 / decoded.resolution_scale,
                natural_height: decoded.height as f64 / decoded.resolution_scale,
                resolution_scale: decoded.resolution_scale,
                orientation: decoded.orientation,
                known_to_be_opaque: decoded.KnownToBeOpaque(),
                is_cors_same_origin: decoded.is_cors_same_origin,
            };
            self.CommitImage(
                image.source.clone(),
                decoded,
                Some(image.content.clone()),
                client,
            );
            self.CompleteHTMLImageContent(&image.content, Some(metadata), false);
            if document_image {
                self.document_image_sources
                    .borrow_mut()
                    .insert(id, image.source.clone());
            }
            Ok(())
        });
        match decoded {
            Ok(()) => {}
            Err(e) => {
                if let Some(resource_id) = created_document_image {
                    self.engine.Context().ReleaseDocumentImage(resource_id);
                }
                self.engine.RemoveImageFromMemoryCache(&image.resource);
                self.CompleteHTMLImageContent(
                    &image.content,
                    None,
                    image.resource.AccessCheckFailed(),
                );
                let invalidation = dom::image_resource::ImageNotifyFailed(
                    &mut self.document.borrow_mut(),
                    image.source.clone(),
                );
                client.Host().InvalidateLifecycle(invalidation);
                client.Host().DidFailResource(&image.url, &e.to_string());
            }
        }
    }
    fn BeginVideoResult(
        &self,
        video: &mut PendingVideo,
        result: ResourceLoadResult,
    ) -> io::Result<loader::fetch::decode::VideoDecodeJob> {
        let Some(response) = result.response else {
            return Err(io::Error::other(result.error));
        };
        video.is_cors_same_origin = Some(self.engine.Context().IsSameOriginWithDocument(&response.final_url));
        let declared = response.mime_type.split(';').next().unwrap_or("").trim();
        let mime_type = if matches!(declared, "video/mp4" | "video/quicktime") {
            declared
        } else if video.url.to_ascii_lowercase().ends_with(".mov") {
            "video/quicktime"
        } else {
            "video/mp4"
        };
        self.engine.Context()
            .BeginVideoFrameDecode(Arc::from(response.body), mime_type)
    }
    fn ApplyVideoResult(
        &self,
        video: PendingVideo,
        result: io::Result<loader::fetch::DecodedVideoFrame>,
        client: &mut dyn DocumentResourceFetcherClient,
    ) {
        match result {
            Ok(decoded) => {
                let bitmap = decoded.image;
                // The original multiplanar frame is retained for the
                // compositor; `frame` is the independent software
                // VideoPainter fallback.
                let frame = PaintImage {
                    id: decoded.resource_id,
                    paint_image_id: image_resource::PaintImageId::allocate(),
                    compositor_metadata: Ok(image_resource::PaintImageMetadata {
                        animation: image_resource::PaintImageAnimationMetadata::Known(
                            image_resource::PaintImageAnimationInfo {
                                animation_type: image_resource::PaintImageAnimationType::Video,
                                repetition_count: image_resource::ANIMATION_NONE,
                                frame_count: 1,
                            },
                        ),
                        completion_state: image_resource::PaintImageCompletionState::Done,
                        is_multipart: false,
                    }),
                    revision: 1,
                    width: bitmap.width,
                    height: bitmap.height,
                    is_cors_same_origin: video.is_cors_same_origin.unwrap_or(false),
                    orientation: bitmap.orientation,
                    hot_spot: bitmap.hot_spot,
                    alpha_type: bitmap.alpha_type,
                    content: PaintImageContent::Bitmap(self.engine.Context().RetainImagePixels(bitmap.rgba8)),
                    ..Default::default()
                };
                let invalidation = dom::image_resource::SetCurrentVideoFrame(
                    &mut self.document.borrow_mut(),
                    &mut self.images.borrow_mut(),
                    video.node_id,
                    frame,
                    &decoded.resource,
                );
                client
                    .Host()
                    .PresentVideoFrame(video.node_id, decoded.resource);
                client.Host().InvalidateLifecycle(invalidation);
            }
            Err(error) => {
                client.Host().DidFailResource(&video.url, &error.to_string());
            }
        }
    }
    /// A changed img request may revisit its previous URL before a queued DOM
    /// event runs. Deduplication must follow the request, not the URL forever.
    pub fn DispatchImageEvent(
        &self,
        id: u64,
        loaded: bool,
        client: &mut dyn DocumentResourceFetcherClient,
    ) {
        if !client.HasJavaScript() {
            return;
        }
        let ticket = {
            let owner = self.document.borrow();
            let d = owner.GetDocument();
            d.FindNodeById(id)
                .and_then(|node| d.ExistingHTMLImageLoader(node))
                .and_then(|loader| loader.EventTicket())
        };
        if ticket.is_some_and(|ticket| {
            (ticket.event == dom::persistent_document::ImageLoaderEvent::Load) == loaded
        }) {
            client.DispatchImageEvent(id, loaded);
        }
    }
    // cpp: browser/browser.cc:1359-1393
    pub fn QueueReferencedImages(&self) -> io::Result<bool> {
        let mut requests = Vec::new();
        let mut selections = Vec::new();
        let mut loader_nodes = Vec::new();
        let selector = self.responsive_image_selector.borrow().clone();
        fn request(
            source: &str,
            resolve: bool,
            blocks_load: bool,
            referrer_policy: Option<ReferrerPolicy>,
            admitted: &RequestSet<String>,
            seen: &mut HashSet<String>,
            requests: &mut Vec<(String, bool, bool, Option<ReferrerPolicy>)>,
        ) {
            // QueueImage uses this exact source key for admission. Keep the
            // first occurrence, without cloning/resolving every repeated owner.
            // CSS sources already carry their stylesheet base via ResolveCSSURLs;
            // distinct DOM/CSS source strings remain distinct requests.
            if !admitted.contains(source) && seen.insert(source.to_owned()) {
                requests.push((source.to_owned(), resolve, blocks_load, referrer_policy));
            } else if blocks_load {
                if let Some(request) = requests.iter_mut().find(|request| request.0 == source) {
                    request.2 = true;
                }
            }
        }
        fn image_node(
            d: &Document,
            i: usize,
            selector: Option<&ResponsiveImageSelector>,
            is_loaded: &dyn Fn(&str) -> bool,
            _admitted: &RequestSet<String>,
            _seen: &mut HashSet<String>,
            _requests: &mut Vec<(String, bool, bool, Option<ReferrerPolicy>)>,
            selections: &mut Vec<(
                usize,
                Option<dom::persistent_document::ResponsiveImageSelection>,
            )>,
        ) {
            let n = d.Node(i);
            debug_assert!(
                n.IsHTMLElement("img")
                    || d.InputType(i) == Some(dom::persistent_document::DOMInputType::kImage)
            );
            let selection = if let Some(selector) = selector.filter(|_| n.IsHTMLElement("img")) {
                selector(d, i, is_loaded)
            } else {
                n.FindAttribute("src")
                    .filter(|attribute| !attribute.value.is_empty())
                    .map(
                        |attribute| dom::persistent_document::ResponsiveImageSelection {
                            source: attribute.value.clone(),
                            density: None,
                        },
                    )
            };
            selections.push((i, selection));
        }
        {
            let owner = self.document.borrow();
            let d = owner.GetDocument();
            let admitted = self.loaded_image_sources.borrow();
            let mut seen = HashSet::new();
            let is_loaded = |source: &str| {
                d.ImageResourceFor(source).is_some() || self.IsLoadedImageSource(source)
            };
            let key = d.CollectionMembershipKey();
            let mut cached = self.referenced_image_owners.borrow_mut();
            if key.is_none() || cached.as_ref().is_none_or(|owners| owners.key != key) {
                fn visit(
                    d: &Document,
                    node: usize,
                    order: &mut HashMap<usize, usize>,
                    image_nodes: &mut Vec<usize>,
                ) {
                    order.insert(node, order.len());
                    if d.Node(node).IsHTMLElement("img")
                        || d.IsVideoElement(node)
                        || d.InputType(node) == Some(dom::persistent_document::DOMInputType::kImage)
                    {
                        image_nodes.push(node);
                    }
                    // Blink resolves pending resources for shadow descendants
                    // before light children, including unassigned light DOM.
                    if let Some(shadow_root) = d.ShadowRoot(node) {
                        visit(d, shadow_root, order, image_nodes);
                    }
                    for &child in d.Node(node).Children() {
                        visit(d, child, order, image_nodes);
                    }
                }
                let mut order = HashMap::new();
                let mut image_nodes = Vec::new();
                visit(d, d.Root(), &mut order, &mut image_nodes);
                // ImageLoader belongs to HTMLImageElement and also operates
                // while detached. Preserve the previous arena creation order.
                for node in 0..d.NodeCount() {
                    if !d.IsConnectedToDocument(node)
                        && (d.Node(node).IsHTMLElement("img")
                            || d.InputType(node)
                                == Some(dom::persistent_document::DOMInputType::kImage))
                    {
                        order.insert(node, order.len());
                        image_nodes.push(node);
                    }
                }
                *cached = Some(ReferencedImageOwners {
                    key,
                    order,
                    image_nodes,
                });
            }
            let owners = cached.as_ref().unwrap();
            let mut style_owners = d
                .ReferencedStyleImageConsumers()
                .into_iter()
                .filter_map(|(node, sources)| {
                    owners
                        .order
                        .get(&node)
                        .copied()
                        .map(|order| (order, sources))
                })
                .collect::<Vec<_>>();
            style_owners.sort_unstable_by_key(|(order, _)| *order);
            let mut style = style_owners.into_iter().peekable();
            for &node in &owners.image_nodes {
                let node_order = owners.order[&node];
                while style.peek().is_some_and(|(order, _)| *order < node_order) {
                    for source in style.next().unwrap().1.iter() {
                        if !source.is_empty() {
                            request(
                                source,
                                true,
                                true,
                                None,
                                &admitted,
                                &mut seen,
                                &mut requests,
                            );
                        }
                    }
                }
                // HTMLVideoElement shares the image loader for its poster.
                // Its src belongs to playback, never to image selection.
                if d.IsVideoElement(node) {
                    if d.ExistingHTMLImageLoader(node).is_some() || !d.VideoImageSourceURL(node).is_empty() {
                        use dom::persistent_document::VideoPosterUpdate;
                        if matches!(d.VideoUpdatePosterImage(node), VideoPosterUpdate::UpdateImageLoader
                            | VideoPosterUpdate::EnqueueMicrotask)
                        {
                            loader_nodes.push(node);
                        }
                    }
                } else {
                    image_node(
                        d,
                        node,
                        selector.as_deref(),
                        &is_loaded,
                        &admitted,
                        &mut seen,
                        &mut requests,
                        &mut selections,
                    );
                    loader_nodes.push(node);
                }
                if style.peek().is_some_and(|(order, _)| *order == node_order) {
                    for source in style.next().unwrap().1.iter() {
                        if !source.is_empty() {
                            request(
                                source,
                                true,
                                true,
                                None,
                                &admitted,
                                &mut seen,
                                &mut requests,
                            );
                        }
                    }
                }
            }
            for (_, sources) in style {
                for source in sources.iter() {
                    if !source.is_empty() {
                        request(
                            source,
                            true,
                            true,
                            None,
                            &admitted,
                            &mut seen,
                            &mut requests,
                        );
                    }
                }
            }
            if key.is_none() {
                cached.take();
            }
        }
        let selection_changed = {
            let mut owner = self.document.borrow_mut();
            let document = owner.GetDocumentMut();
            let mut selection_changed = false;
            for (node, selection) in selections {
                selection_changed |= document.SetResponsiveImageSelection(node, selection);
            }
            selection_changed
        };
        for (source, resolve, blocks_load, referrer_policy) in requests {
            let url = if resolve {
                Some(ResolveUrl(&self.base_url.borrow(), &source)?)
            } else {
                None
            };
            self.QueueImageWithPolicy(&source, url.as_deref(), blocks_load, referrer_policy)?;
        }
        for node in loader_nodes {
            self.UpdateHTMLImageLoader(
                node,
                dom::persistent_document::ImageLoaderUpdate::Normal,
                false,
            )?;
        }
        if foundation::WEB_MODULES.svg.is_some() {
            self.QueueReferencedSVGImages()?;
        }
        // This separate pass is solely for the platform still-frame decoder.
        // Normal media loads belong to the player. Poster images have already
        // gone through the image loader, independently of playback support.
        if self.engine.Context().HasVideoFrameDecoder() {
            self.QueueReferencedVideos()?;
        }
        Ok(selection_changed)
    }
    /// SVGImageLoader (core/svg/svg_image_loader.cc over ImageLoader):
    /// SVGImageElement::SvgAttributeChanged / InsertedInto run
    /// ImageLoader::UpdateFromElement for the element's href
    /// (svg_image_element.cc:115-181, ImageSourceURL = SVGURIReference::href,
    /// then xlink:href). The completed ImageResourceContent is the
    /// LayoutSVGImage's LayoutImageResource; the Document catalog keys it by
    /// the href source, which LayoutSVGImage resolves. The loader delays the
    /// load event until the image finishes (ImageLoader's
    /// delay_until_image_notify_finished_).
    fn QueueReferencedSVGImages(&self) -> io::Result<()> {
        let sources = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            (0..document.NodeCount())
                .filter_map(|index| {
                    let element = document.Node(index);
                    if !document.IsConnectedToDocument(index)
                        || !element.IsElement("image", dom::persistent_document::DOMNamespace::kSVG)
                    {
                        return None;
                    }
                    let href = element
                        .FindAttribute("href")
                        .or_else(|| element.FindAttribute("xlink:href"))
                        .map(|attribute| attribute.value.trim().to_owned())
                        .filter(|href| !href.is_empty() && !href.starts_with('#'))?;
                    (!self.loaded_image_sources.borrow().contains(&href)
                        && document.ImageResourceFor(&href).is_none())
                    .then_some(href)
                })
                .collect::<Vec<_>>()
        };
        for source in sources {
            let url = ResolveUrl(&self.base_url.borrow(), &source)?;
            self.QueueImageWithPolicy(&source, Some(&url), true, None)?;
        }
        Ok(())
    }

    // cpp: core/html/media/html_media_element.cc:1309-1405
    fn QueueReferencedVideos(&self) -> io::Result<()> {
        let requests = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let attempted = self.attempted_video_nodes.borrow();
            (0..document.NodeCount())
                .filter_map(|index| {
                    let video = document.Node(index);
                    if !document.IsConnectedToDocument(index)
                        || !video.IsHTMLElement("video")
                        || attempted.contains(&video.Id())
                        || document.VideoFrameMetadataFor(video.Id()).is_some()
                    {
                        return None;
                    }
                    let direct = video
                        .FindAttribute("src")
                        .filter(|attribute| !attribute.value.is_empty())
                        .map(|attribute| attribute.value.clone());
                    let child_source = video.Children().iter().find_map(|&child| {
                        let source = document.Node(child);
                        if !source.IsHTMLElement("source")
                            || source.FindAttribute("type").is_some_and(|kind| {
                                !matches!(
                                    kind.value.split(';').next().unwrap_or("").trim(),
                                    "video/mp4" | "video/quicktime" | ""
                                )
                            })
                        {
                            return None;
                        }
                        source
                            .FindAttribute("src")
                            .filter(|attribute| !attribute.value.is_empty())
                            .map(|attribute| attribute.value.clone())
                    });
                    direct.or(child_source).map(|source| (video.Id(), source))
                })
                .collect::<Vec<_>>()
        };
        for (node_id, source) in requests {
            let url = ResolveUrl(&self.base_url.borrow(), &source)?;
            let resource = self.engine.Start(URLRequest {
                url: url.clone(),
                destination: RequestDestination::kVideo,
                ..Default::default()
            });
            self.attempted_video_nodes.borrow_mut().insert(node_id);
            self.pending_videos.borrow_mut().push(PendingVideo {
                node_id,
                url,
                resource,
                decode: None,
                is_cors_same_origin: None,
            });
        }
        Ok(())
    }
    pub fn HasPendingImages(&self) -> bool {
        !self.pending_images.borrow().is_empty()
            || !self.pending_videos.borrow().is_empty()
            || !self.html_images.tasks.borrow().is_empty()
            || !self.html_images.ready_events.borrow().is_empty()
    }
    /// Viewport observation is useful only while an image can still be
    /// promoted or reprioritized. Loaded resources must not keep forcing a
    /// lifecycle geometry pass on every animation/scroll frame.
    pub fn HasViewportImageWork(&self) -> bool {
        !self.deferred_images.borrow().is_empty() || !self.pending_images.borrow().is_empty()
    }
    pub fn HasPendingLoadBlockingImages(&self) -> bool {
        self.pending_images
            .borrow()
            .iter()
            .any(|image| image.blocks_load)
    }
    pub fn HasAnimatedImages(&self) -> bool {
        self.engine.Context().HasAnimatedImages()
    }
    /// Publish the concrete environment for one SVG image use. Chromium's
    /// SVGImageForContainer owns this value per paint client. Rechrom's
    /// records each returned frame as a ContainerKey variant; callers may
    /// therefore configure multiple simultaneous uses without overwriting an
    /// earlier client's recording.
    ///
    pub fn ConfigureDocumentImageContainer(
        &self,
        resource_id: image_resource::ImageId,
        container: ContainerKey,
        preferred_color_scheme: u8,
        client: &mut dyn DocumentResourceFetcherClient,
    ) -> io::Result<bool> {
        self.ConfigureDocumentImageContainerWithView(
            resource_id,
            container,
            preferred_color_scheme,
            None,
            client,
        )
    }

    /// An explicit view preserves the caller's SVGImageViewInfo decision.
    /// `Some("")` denotes SVGImageForContainer::Create's null viewinfo;
    /// ordinary image uses resolve the resource URL fragment with `None`.
    pub fn ConfigureDocumentImageContainerWithView(
        &self,
        resource_id: image_resource::ImageId,
        mut container: ContainerKey,
        preferred_color_scheme: u8,
        view_specification: Option<&str>,
        client: &mut dyn DocumentResourceFetcherClient,
    ) -> io::Result<bool> {
        // StyleFetchedImage::GetImage / LayoutImageResource create an
        // SVGImageForContainer only over content that HasImage() and has no
        // ErrorOccurred() (style_fetched_image.cc:108,230-242;
        // image_resource_content.cc:332,689-691). A resource this Document
        // never committed as an SVGImage (failed fetch or decode, another
        // Document's image, a released image) gets no container.
        let Some(source) = self
            .document_image_sources
            .borrow()
            .get(&resource_id)
            .cloned()
        else {
            return Ok(false);
        };
        if !self.engine.Context().HasDocumentImage(resource_id) {
            return Ok(false);
        }
        // The resource owner, rather than a paint caller's previous current
        // frame, supplies the view. This prevents one use from inheriting a
        // last-recorded fragment and keeps ContainerKey variant lookup exact.
        container.view_specification = view_specification
            .unwrap_or_else(|| SVGImageViewSpecification(&source))
            .to_owned();
        if !container.preferred_color_scheme_is_explicit {
            container.preferred_color_scheme = preferred_color_scheme;
            container.preferred_color_scheme_is_explicit = true;
        }
        let effects = self.engine.Context().MutateDocumentImage(DecodeMutation::SetContainer {
            resource_id,
            container,
        })?;
        for effect in effects {
            match effect {
                DecodeEffect::DocumentImageFrameChanged { frame } => {
                    self.DocumentImageFrameChanged(&source, frame, client)
                }
                DecodeEffect::DocumentImageIntrinsicSizeChanged {
                    resource_id,
                    revision,
                    size,
                } => self.DocumentImageSizeChanged(&source, resource_id, revision, size, client),
                DecodeEffect::RequestBeginFrame { .. } => {}
            }
        }
        Ok(true)
    }
    /// Sample nested document-image timelines at the embedder's rendering
    /// opportunity.  This emits ordinary immutable image frames; Page and
    /// layout never retain or inspect the SVG animation implementation.
    pub fn SampleAnimatedImages(
        &self,
        frame_time: Instant,
        begin_frame_sequence: u64,
        client: &mut dyn DocumentResourceFetcherClient,
    ) -> io::Result<usize> {
        let mut sampled = 0;
        for effect in self
            .engine.Context()
            .AdvanceDocumentImages(frame_time, begin_frame_sequence)?
        {
            match effect {
                // SVGImage::ServiceAnimations notifies only the
                // ImageResourceContent that owns the image
                // (svg_image_chrome_client.cc:132-146). The engine advances
                // only this Document's SVGImages; one whose content was never
                // committed (no source) has no observer to notify.
                DecodeEffect::DocumentImageFrameChanged { frame } => {
                    let Some(source) = self
                        .document_image_sources
                        .borrow()
                        .get(&frame.resource_id)
                        .cloned()
                    else {
                        continue;
                    };
                    self.DocumentImageFrameChanged(&source, frame, client);
                    sampled += 1;
                }
                DecodeEffect::DocumentImageIntrinsicSizeChanged {
                    resource_id,
                    revision,
                    size,
                } => {
                    let Some(source) = self
                        .document_image_sources
                        .borrow()
                        .get(&resource_id)
                        .cloned()
                    else {
                        continue;
                    };
                    self.DocumentImageSizeChanged(&source, resource_id, revision, size, client);
                }
                DecodeEffect::RequestBeginFrame { .. } => {}
            }
        }
        Ok(sampled)
    }
    pub fn HasPendingFonts(&self) -> bool {
        if !WEB_FONT_RESOURCES {
            return false;
        }
        self.FontContext().pending_fonts.borrow().iter().any(|face| {
            face.selected
                && face.owner.LoadStatus() == dom::font_loading::FontFaceLoadStatus::Loading
        }) || self.FontContext()
            .preloads
            .borrow()
            .values()
            .any(|(_, preload)| preload.Finished().is_none() && preload.HasResource())
    }
    /// Poll the current image set once. Page receives mutations/events only for
    /// completed requests; outstanding IO never causes a wait here.
    pub fn PollPendingImages(&self, client: &mut dyn DocumentResourceFetcherClient) -> usize {
        self.PollPendingImagesWithBudget(client, usize::MAX)
    }
    /// Apply at most max_completions responses. Page combines this allowance
    /// with its other ready work; synchronous adapters keep the unbounded poll.
    pub fn PollPendingImagesWithBudget(
        &self,
        client: &mut dyn DocumentResourceFetcherClient,
        max_completions: usize,
    ) -> usize {
        self.RunPendingHTMLImageLoaderTasks();
        let started = browser_tracing::profile_input()
            .then(std::time::Instant::now);
        let count = self.pending_images.borrow().len();
        let mut completed = 0;
        let mut admitted = 0;
        let mut index = 0;
        for _ in 0..count {
            if completed + admitted >= max_completions {
                break;
            }
            let mut image = {
                let mut images = self.pending_images.borrow_mut();
                if index >= images.len() {
                    break;
                }
                images.remove(index)
            };
            let result = if let Some(job) = &mut image.decode {
                job.poll()
            } else if image.resource.Poll() {
                let response = image.resource.TakeResult();
                match self.BeginImageResult(&mut image, response) {
                    Ok(mut job) => {
                        let result = job.poll();
                        if result.is_none() {
                            admitted += 1;
                        }
                        image.decode = Some(job);
                        result
                    }
                    Err(error) => Some(Err(error)),
                }
            } else {
                None
            };
            let Some(result) = result else {
                self.pending_images.borrow_mut().insert(index, image);
                index += 1;
                continue;
            };
            self.ApplyImageResult(image, result, client);
            completed += 1;
        }
        let video_count = self.pending_videos.borrow().len();
        let mut video_index = 0;
        for _ in 0..video_count {
            if completed + admitted >= max_completions {
                break;
            }
            let mut video = {
                let mut videos = self.pending_videos.borrow_mut();
                if video_index >= videos.len() {
                    break;
                }
                videos.remove(video_index)
            };
            let result = if let Some(job) = &mut video.decode {
                job.poll()
            } else if video.resource.Poll() {
                let response = video.resource.TakeResult();
                match self.BeginVideoResult(&mut video, response) {
                    Ok(mut job) => {
                        let result = job.poll();
                        if result.is_none() {
                            admitted += 1;
                        }
                        video.decode = Some(job);
                        result
                    }
                    Err(error) => Some(Err(error)),
                }
            } else {
                None
            };
            let Some(result) = result else {
                self.pending_videos.borrow_mut().insert(video_index, video);
                video_index += 1;
                continue;
            };
            self.ApplyVideoResult(video, result, client);
            completed += 1;
        }
        // ImageLoader::ImageNotifyFinished (image_loader.cc) runs inside the
        // task that finished the image (the response or decode completion
        // counted above, or an ImageLoader update task) and only posts the
        // load/error DOM-manipulation task. Posting is not another resource
        // completion: it consumes no part of this turn's allowance, and the
        // events owed by completions of this very pass are posted now, so
        // the queued task runs on the next turn.
        let events = std::mem::take(&mut *self.html_images.ready_events.borrow_mut());
        for ticket in events {
            if client.HasJavaScript() {
                // The posted task consumes the owed event and releases its
                // load-event delay when it dispatches
                // (HTMLImageLoader::BeginEventDispatch). Consuming it here
                // would leave the queued task nothing to dispatch.
                if ticket.loader.EventTicket().is_some_and(|current| {
                    current.generation == ticket.generation && current.event == ticket.event
                }) {
                    client.DispatchImageEvent(
                        ticket.loader.Element().Id(),
                        ticket.event == dom::persistent_document::ImageLoaderEvent::Load,
                    );
                }
            } else {
                // A Document without script dispatches no element event:
                // the owed event and its load-event delay end here.
                drop(ticket.loader.BeginEventDispatch(&ticket));
            }
        }
        if let Some(start) = started {
            if start.elapsed().as_millis() >= 50 {
                eprintln!(
                    "image-poll-profile initial={count} completed={completed} pending={} ms={:.3}",
                    self.pending_images.borrow().len() + self.pending_videos.borrow().len(),
                    start.elapsed().as_secs_f64() * 1000.0
                );
            }
        }
        completed
    }
    /// One font admission/completion pass. A failed source's fallback is
    /// admitted on a later pass, preserving source order without a busy wait.
    pub fn PollPendingFonts(&self, client: &mut dyn DocumentResourceFetcherClient) -> usize {
        self.PollPendingFontsWithBudget(client, usize::MAX)
    }
    pub fn PollPendingFontsWithBudget(
        &self,
        client: &mut dyn DocumentResourceFetcherClient,
        max_completions: usize,
    ) -> usize {
        if !WEB_FONT_RESOURCES {
            return 0;
        }
        self.StartPendingFonts();
        let resources = self.FontResourcesSnapshot();
        let mut completed = 0;
        let mut failures = Vec::new();
        for resource in resources {
            if completed >= max_completions {
                break;
            }
            if resource.Poll() {
                completed += 1;
                // A single transfer can serve several faces. Record its URL
                // once before a fallback replaces the failed source.
                if let Some(Err(error)) = resource.Decoded() {
                    let fonts = self.FontContext().pending_fonts.borrow();
                    if let Some(url) = fonts.iter().find_map(|face| {
                        if !Rc::ptr_eq(face.resource.as_ref()?, &resource) {
                            return None;
                        }
                        match face.sources.get(face.next_url)? {
                            font_face_resources::FaceSource::Remote(url) => Some(url.clone()),
                            font_face_resources::FaceSource::Local(_) => None,
                        }
                    }) {
                        failures.push((url, error));
                    }
                }
            }
        }
        for (owner, font) in self.CompleteFontResources() {
            self.FontFaceCacheChanged(owner, font, client);
        }
        self.PrepareFontFaces();
        for (url, error) in failures {
            client.Host().DidFailResource(&url, &error);
        }
        completed
    }
    /// The ready font responses of this Document applied after its layout
    /// (FontFaceSetDocument::DidLayout, core/css/font_face_set_document.cc,
    /// and RemoteFontFaceSource::NotifyFinished for the responses that
    /// arrived meanwhile). A font completion changes the FontFaceCache and
    /// reports only to the frame's own resource host (Document::
    /// ScheduleLayoutTreeUpdate); it dispatches no DOM listener, so one
    /// client serves every frame. Returns the completed loads.
    pub fn PollPendingFontsAfterLayout(&self, host: &dyn DocumentResourceHost) -> usize {
        self.PollPendingFonts(&mut FontCompletionClient { host })
    }
}

/// The fetcher client of a font-only completion pass: the frame's resource
/// host, and no event delivery (FontFace load events are queued on the
/// FontFaceSet by its owner, never dispatched from this pass).
struct FontCompletionClient<'a> {
    host: &'a dyn DocumentResourceHost,
}
impl DocumentResourceFetcherClient for FontCompletionClient<'_> {
    fn Host(&self) -> &dyn DocumentResourceHost {
        self.host
    }
    fn DispatchImageEvent(&mut self, _: u64, _: bool) {
        unreachable!("font completion cannot dispatch an image event");
    }
    fn DispatchStyleSheetEvent(&mut self, _: crate::LinkStyleEvent) {
        unreachable!("font completion cannot dispatch a stylesheet event");
    }
    fn HasJavaScript(&self) -> bool {
        false
    }
}

impl DocumentResourceFetcher {
    // cpp: browser/browser.cc:1395-1407
    /// Existing synchronous adapter, used until Page's frame loop polls loads.
    pub fn LoadPendingImages(&self, client: &mut dyn DocumentResourceFetcherClient) {
        while self.HasPendingImages() {
            if self.PollPendingImages(client) == 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
    // cpp: browser/browser.cc:1409-1425
    pub fn LoadPendingFonts(&self, client: &mut dyn DocumentResourceFetcherClient) {
        while self.HasPendingFonts() {
            self.PollPendingFonts(client);
            if self.HasPendingFonts() {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        // Keep dormant and completed faces available for later text demand.
        // Resource handles are released by PollPendingFonts at completion.
    }
}

// Preserve the existing known resource-error boundary for document images and
// owner-side commit. Unknown invariant failures remain Page failures.
fn ImageResultBoundary<T>(work: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    let decoded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
    match decoded {
        Ok(result) => result,
        Err(error) => {
            if let Some(error) = error.downcast_ref::<dom::error::DOMException>() {
                Err(io::Error::other(error.to_string()))
            } else if let Some(error) = error.downcast_ref::<foundation::UnsupportedLayout>() {
                Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    error.to_string(),
                ))
            } else {
                std::panic::resume_unwind(error)
            }
        }
    }
}

mod html_image_loader;
mod image_priority;
mod lazy_load_image_observer;
pub use lazy_load_image_observer::LazyLoadImageObserver;
mod auto_sizes_resize_observer;
pub use auto_sizes_resize_observer::LazyLoadedAutoSizedImgResizeObserverDelegate;
