use crate::{IResourceFetchEngine, ResourceFetchContext, ResourceLoader};
use memory_allocator::MemoryAllocator;
use crate::decode::{DecodeEngine, IDecodeEngine};
use image_resource::ImageId;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    io,
    rc::Rc,
};
use loader_network::{ReferrerPolicy, URLLoader, URLRequest, URLStreamOperation, URLWakeCallback};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ResourceRequestKey {
    url: String,
    referrer: String,
    referrer_policy: Option<ReferrerPolicy>,
    destination: u8,
    method: String,
    body: Vec<u8>,
    headers: Vec<(String, String)>,
    fetch_identity: Option<(
        loader_network::FetchMode,
        loader_network::FetchCredentialsMode,
        loader_network::FetchOrigin,
    )>,
}

impl From<&URLRequest> for ResourceRequestKey {
    fn from(request: &URLRequest) -> Self {
        Self {
            url: request.url.clone(),
            referrer: request.referrer.clone(),
            referrer_policy: request.referrer_policy,
            destination: request.destination as u8,
            method: request.method.clone(),
            body: request.body.clone(),
            headers: request.headers.clone(),
            fetch_identity: request.fetch.as_ref().map(|fetch| {
                (
                    fetch.mode,
                    fetch.credentials,
                    fetch.requestor_origin.clone(),
                )
            }),
        }
    }
}

/// The default per-document request engine. No DOM or client borrows survive
/// an admission, completion or cancellation callback.
pub struct ResourceFetcher {
    pub(crate) context: ResourceFetchContext,
    pub(crate) fetcher_loaders: Rc<crate::fetcher_lifecycle::FetcherLoaderSets>,
    pub(crate) is_in_request_resource: Rc<Cell<bool>>,
    pub(crate) raw_loads: RefCell<HashMap<u64, crate::raw_resource::RawLoad>>,
    pub(crate) text_track_resources:
        RefCell<HashMap<u64, Rc<crate::text_track_resource::TextTrackResource>>>,
    pub(crate) raw_inflight_bytes: Cell<u32>,
    loads: RefCell<
        HashMap<ResourceRequestKey, Rc<RefCell<crate::resource_loader::SharedResourceLoad>>>,
    >,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ResourceMemoryDiagnostics {
    pub cached_loads: usize,
    pub loading: usize,
    pub encoded_response_capacity: usize,
    pub raw_loading: usize,
    pub keepalive_inflight_bytes: u32,
}
/// Loader-internal admission of an already decoded bitmap. The ID comes
/// from the receiving document's allocator, just like BeginImageDecode.
pub fn RegisterEmbeddedImage(fetcher: &dyn IResourceFetchEngine) -> io::Result<ImageId> {
    fetcher.Context().AllocateImageId()
}

impl ResourceFetcher {
    pub fn new(loader: Rc<RefCell<dyn URLLoader>>, document_url: String) -> Self {
        Self::WithDecodeEngine(loader, Rc::new(DecodeEngine::new()), document_url)
    }

    pub fn WithDecodeEngine(
        loader: Rc<RefCell<dyn URLLoader>>,
        decode: Rc<dyn IDecodeEngine>,
        document_url: String,
    ) -> Self {
        Self::WithDecodeEngineIn(loader, decode, document_url, MemoryAllocator::default())
    }

    pub fn WithDecodeEngineIn(
        loader: Rc<RefCell<dyn URLLoader>>,
        decode: Rc<dyn IDecodeEngine>,
        document_url: String,
        allocator: MemoryAllocator,
    ) -> Self {
        Self::WithContext(ResourceFetchContext::new(loader, decode, document_url, allocator))
    }

    pub fn WithContext(context: ResourceFetchContext) -> Self {
        Self {
            context,
            fetcher_loaders: Default::default(),
            is_in_request_resource: Default::default(),
            raw_loads: RefCell::new(HashMap::new()),
            text_track_resources: RefCell::new(HashMap::new()),
            raw_inflight_bytes: Cell::new(0),
            loads: RefCell::new(HashMap::new()),
        }
    }

    fn DetachRawResources(&self) {
        self.context.raw_observer.borrow_mut().take();
        for load in self.raw_loads.borrow_mut().values_mut() {
            if load.fetch.keepalive {
                let was_loading = load.loader.Status() == crate::ResourceLoadStatus::kLoading;
                // The native network owner detaches even when a caller still
                // holds a Resource handle. Timeout begins at disconnection.
                if let Err(error) = load.loader.DetachForKeepalive() {
                    browser_tracing::instant_with_text(
                        "resource",
                        "RawResourceDetachFailed",
                        &error.to_string(),
                        &[],
                    );
                    ResourceLoader::CancelShared(&load.loader.Shared());
                }
                if was_loading
                    && !load
                        .fetch
                        .failed
                        .swap(true, std::sync::atomic::Ordering::AcqRel)
                {
                    load.fetch.metrics.Record(
                        load.fetch.context,
                        loader_network::FetchKeepaliveRequestState::Failed,
                        false,
                    );
                }
                load.fetch
                    .context_detached
                    .store(true, std::sync::atomic::Ordering::Release);
            } else {
                ResourceLoader::CancelShared(&load.loader.Shared());
            }
        }
        self.raw_loads.borrow_mut().clear();
        self.raw_inflight_bytes.set(0);
    }
}

impl IResourceFetchEngine for ResourceFetcher {
    fn MemoryDiagnostics(&self) -> ResourceMemoryDiagnostics {
        let loads = self.loads.borrow();
        let mut usage = ResourceMemoryDiagnostics {
            cached_loads: loads.len(),
            raw_loading: self.raw_loads.borrow().len(),
            keepalive_inflight_bytes: self.raw_inflight_bytes.get(),
            ..Default::default()
        };
        for load in loads.values() {
            let (loading, capacity) = load.borrow().MemoryUsage();
            usage.loading += usize::from(loading);
            usage.encoded_response_capacity =
                usage.encoded_response_capacity.saturating_add(capacity);
        }
        usage
    }
    fn Context(&self) -> &ResourceFetchContext {
        &self.context
    }

    fn ForDocument(&self, url: String) -> Rc<dyn IResourceFetchEngine> {
        Rc::new(Self::WithContext(self.context.ForDocument(url)))
    }

    fn StartWithLoadEventPolicy(
        &self,
        request: URLRequest,
        policy: crate::ResourceLoadEventPolicy,
    ) -> ResourceLoader {
        let _request = crate::fetcher_lifecycle::RequestResourceScope::new(
            self.is_in_request_resource.clone(),
        );

        if request.fetch.as_ref().is_some_and(|fetch| {
            fetch.keepalive
                || !matches!(
                    (request.destination, fetch.context),
                    (
                        loader_network::RequestDestination::kImage,
                        weborigin::content_security_policy::CSPRequestContext::Image
                            | weborigin::content_security_policy::CSPRequestContext::ImageSet
                    ) | (
                        loader_network::RequestDestination::kFont,
                        weborigin::content_security_policy::CSPRequestContext::Font
                    )
                )
        }) {
            return ResourceLoader::Failed(
                "typed RawResource FetchParameters require FetchRaw admission",
            );
        }

        if !self.context.active.get() {
            return ResourceLoader::Failed("resource engine is cancelled");
        }
        let request = self.context.NormalizeRequest(request);
        // Chromium's ResourceFetcher/MemoryCache coalesces identical in-flight
        // subresource loads. Keep that ownership here at the document resource
        // boundary: callers still receive independent handles, while one
        // transport operation and one immutable terminal response are shared.
        // Non-idempotent requests retain one operation per call.
        if request.method.eq_ignore_ascii_case("GET")
            && request.body.is_empty()
            && request.encoded_body.is_none()
        {
            let key = ResourceRequestKey::from(&request);
            // ResourceFetcher::MatchPreload / MemoryCache lookup
            // (resource_fetcher.cc, Resource::CanReuse): a speculative
            // preload (HTMLResourcePreloader) carries no typed fetch
            // parameters but was issued for this document with the default
            // no-cors / include-credentials request, so a typed no-cors
            // consumer of the same URL reuses it instead of fetching again.
            let preload_key = request
                .fetch
                .as_ref()
                .filter(|fetch| {
                    fetch.mode == loader_network::FetchMode::NoCors
                        && fetch.credentials == loader_network::FetchCredentialsMode::Include
                })
                .map(|_| ResourceRequestKey {
                    fetch_identity: None,
                    ..key.clone()
                });
            let reused = self.loads.borrow().get(&key).cloned().or_else(|| {
                preload_key.and_then(|preload_key| self.loads.borrow().get(&preload_key).cloned())
            });
            // A cancelled operation is terminal for its existing clients.
            // A new request for this URL must start a fresh transfer.
            if let Some(shared) = reused.filter(|shared| {
                ResourceLoader::ForFetcher(shared.clone()).Status() != crate::ResourceLoadStatus::kCancelled
            }) {
                let mut resource = ResourceLoader::FromShared(shared);
                resource.SetScheduling(&request);
                if policy.BlocksLoad(&request) {
                    resource.PromoteToBlocking();
                }
                browser_tracing::instant_with_text(
                    "resource",
                    "ResourceRequestReused",
                    &request.url,
                    &[
                        ("destination", request.destination as u8 as f64),
                        ("status", resource.Status() as u8 as f64),
                    ],
                );
                if let Some(callback) = self.context.wake_callback.borrow().clone() {
                    resource.SetWakeCallback(callback);
                }
                return resource;
            }
            let mut resource = ResourceLoader::PrepareIn(&request, self.context.response_bodies.clone());
            // ResourceFetcher::RequestResource's StorePerformanceTimingInitiatorInformation.
            resource.StorePerformanceTimingInitiatorInformation(&self.context.resource_timing, &request);
            if policy == crate::ResourceLoadEventPolicy::LinkPreload {
                resource.MarkLinkPreload();
            }
            self.fetcher_loaders.Add(
                &resource,
                if policy.BlocksLoad(&request) {
                    crate::fetcher_lifecycle::LoaderSet::Blocking
                } else {
                    crate::fetcher_lifecycle::LoaderSet::NonBlocking
                },
            );
            resource.StartPrepared(&mut *self.context.loader.borrow_mut(), &request);
            if let Some(callback) = self.context.wake_callback.borrow().clone() {
                resource.SetWakeCallback(callback);
            }
            self.loads.borrow_mut().insert(key, resource.Shared());
            return resource;
        }
        let mut resource = ResourceLoader::PrepareIn(&request, self.context.response_bodies.clone());
        // ResourceFetcher::RequestResource's StorePerformanceTimingInitiatorInformation.
        resource.StorePerformanceTimingInitiatorInformation(&self.context.resource_timing, &request);
        if policy == crate::ResourceLoadEventPolicy::LinkPreload {
            resource.MarkLinkPreload();
        }
        self.fetcher_loaders.Add(
            &resource,
            if policy.BlocksLoad(&request) {
                crate::fetcher_lifecycle::LoaderSet::Blocking
            } else {
                crate::fetcher_lifecycle::LoaderSet::NonBlocking
            },
        );
        resource.StartPrepared(&mut *self.context.loader.borrow_mut(), &request);
        if let Some(callback) = self.context.wake_callback.borrow().clone() {
            resource.SetWakeCallback(callback);
        }
        resource
    }

    /// MemoryCache::ResourceForURL(...)->IsLoaded() equivalent for a request
    /// owned by this document resource engine. This is intentionally a URL
    /// request query rather than a DOM/source-string cache.
    /// ResourceFetcher removes an errored image from MemoryCache, retaining
    /// existing clients' resource identity while allowing a fresh src retry.
    fn RemoveImageFromMemoryCache(&self, resource: &ResourceLoader) {
        if let Some(request) = resource.Request() {
            let key = ResourceRequestKey::from(request.as_ref());
            let mut loads = self.loads.borrow_mut();
            if loads
                .get(&key)
                .is_some_and(|cached| Rc::ptr_eq(cached, &resource.Shared()))
            {
                loads.remove(&key);
            }
        }
    }
    fn ReloadImageWithLoadEventPolicy(
        &self,
        request: URLRequest,
        policy: crate::ResourceLoadEventPolicy,
    ) -> ResourceLoader {
        let normalized = self.context.NormalizeRequest(request.clone());
        self.loads
            .borrow_mut()
            .remove(&ResourceRequestKey::from(&normalized));
        self.StartWithLoadEventPolicy(request, policy)
    }
    fn HasLoaded(&self, request: URLRequest) -> bool {
        let request = self.context.NormalizeRequest(request);
        let key = ResourceRequestKey::from(&request);
        self.loads.borrow().get(&key).is_some_and(|shared| {
            ResourceLoader::ForFetcher(shared.clone()).Status()
                == crate::resource_loader::ResourceLoadStatus::kComplete
        })
    }

    fn StartStream(&self, request: URLRequest) -> io::Result<Box<dyn URLStreamOperation>> {
        if request.fetch.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "typed RawResource FetchParameters require FetchRaw admission",
            ));
        }

        if !self.context.active.get() {
            return Err(io::Error::other("resource engine is cancelled"));
        }
        let request = self.context.NormalizeRequest(request);
        let mut stream = self.context.loader.borrow_mut().LoadStream(&request)?;
        if let Some(callback) = self.context.wake_callback.borrow().clone() {
            stream.SetWakeCallback(callback);
        }
        Ok(stream)
    }

    fn SetWakeCallback(&self, callback: URLWakeCallback) {
        self.context.SetWakeCallback(callback.clone());
        let loads = self.loads.borrow().values().cloned().collect::<Vec<_>>();
        for shared in loads {
            ResourceLoader::ForFetcher(shared).SetWakeCallback(callback.clone());
        }
        for load in self.raw_loads.borrow_mut().values_mut() {
            load.loader.SetWakeCallback(callback.clone());
        }
        for resource in self.text_track_resources.borrow().values() {
            resource.SetWakeCallback(callback.clone());
        }
    }

    fn Cancel(&self) {
        self.context.Detach();
        for shared in self.loads.borrow().values() {
            ResourceLoader::CancelShared(shared);
        }
        self.loads.borrow_mut().clear();
        self.DetachRawResources();
        // This abrupt context cancellation is distinct from StopFetching's
        // synchronous client-delivery path. Include uncached POST/other
        // loaders in the original native membership sets as well as cache.
        for set in [
            crate::fetcher_lifecycle::LoaderSet::NonBlocking,
            crate::fetcher_lifecycle::LoaderSet::Blocking,
        ] {
            for shared in self.fetcher_loaders.Snapshot(set) {
                ResourceLoader::CancelShared(&shared);
            }
        }
        self.CancelTextTrackResources();
        // Only this Document's SVGImages end with its fetch context; the
        // shared decode service keeps serving the Page's other Documents.
        self.context.ReleaseOwnedDocumentImages();
    }

    fn FetchRaw(&self, request: URLRequest) -> crate::RawResource {
        ResourceFetcher::FetchRaw(self, request)
    }

    fn FetchTextTrack(
        &self,
        request: URLRequest,
        client: std::rc::Weak<dyn crate::TextTrackResourceClient>,
    ) -> Rc<crate::TextTrackResource> {
        ResourceFetcher::FetchTextTrack(self, request, client)
    }

    fn HasPendingRawResources(&self) -> bool {
        ResourceFetcher::HasPendingRawResources(self)
    }

    fn PollRawResources(&self) -> usize {
        ResourceFetcher::PollRawResources(self)
    }

    fn BlockingRequestCount(&self) -> usize {
        ResourceFetcher::BlockingRequestCount(self)
    }

    fn IsInRequestResource(&self) -> bool {
        ResourceFetcher::IsInRequestResource(self)
    }

    fn StopFetching(&self) -> io::Result<()> {
        ResourceFetcher::StopFetching(self)
    }

    fn ClearFetchContext(self: Rc<Self>) -> io::Result<()> {
        ResourceFetcher::ClearFetchContext(&self)
    }
}

impl Drop for ResourceFetcher {
    fn drop(&mut self) {
        self.DetachRawResources();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image_resource::ContainerKey;
    use crate::DecodedImageResource;
    use image_decoders::image_decoder::{DecodedImage, ImageDecodeInput, ImageDecoder};
    use image_resource::{CreatedDocumentImage, DocumentImageDecoder};
    use loader_network::{URLLoadOperation, URLResponse};

    struct Pending;
    impl URLLoadOperation for Pending {
        fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
            Ok(None)
        }
    }

    struct Loader(Rc<RefCell<Vec<URLRequest>>>);
    impl URLLoader for Loader {
        fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
            self.0.borrow_mut().push(request.clone());
            Ok(Box::new(Pending))
        }
    }

    struct Ready(Option<URLResponse>);
    impl URLLoadOperation for Ready {
        fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
            Ok(self.0.take())
        }
    }

    struct ReadyLoader(Rc<RefCell<Vec<URLRequest>>>);
    impl URLLoader for ReadyLoader {
        fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
            self.0.borrow_mut().push(request.clone());
            Ok(Box::new(Ready(Some(URLResponse {
                final_url: request.url.clone(),
                status_code: 200,
                body: b"shared".to_vec(),
                ..Default::default()
            }))))
        }
    }

    struct BitmapDecoder;
    impl ImageDecoder for BitmapDecoder {
        fn Decode(&mut self, _: &ImageDecodeInput<'_>) -> io::Result<DecodedImage> {
            Ok(DecodedImage {
                filename_extension: None,
                alpha_type: Default::default(),
                animation: Default::default(),
                width: 1,
                height: 1,
                orientation: Default::default(),
                hot_spot: None,
                animation_frames: Vec::new(),
                rgba8: vec![1, 2, 3, 4],
            })
        }
    }

    struct DocumentDecoder;
    impl DocumentImageDecoder for DocumentDecoder {
        fn can_decode(&self, _: &[u8], _: &str) -> bool {
            false
        }

        fn create(
            &mut self,
            _: ImageId,
            _: &[u8],
            _: &str,
            _: &ContainerKey,
        ) -> io::Result<CreatedDocumentImage> {
            unreachable!("can_decode is false")
        }
    }

    #[test]
    fn document_engine_supplies_referrer_and_owns_image_identity() {
        let requests = Rc::new(RefCell::new(Vec::new()));
        let decode = Rc::new(DecodeEngine::WithDecoders(
            Rc::new(RefCell::new(BitmapDecoder)),
            Rc::new(RefCell::new(DocumentDecoder)),
        ));
        let engine = Rc::new(ResourceFetcher::WithDecodeEngineIn(
            Rc::new(RefCell::new(Loader(requests.clone()))),
            decode,
            "https://example.test/page".into(),
            MemoryAllocator::new("Resources"),
        ));

        let _pending = engine.Start(URLRequest {
            url: "https://example.test/image.png".into(),
            ..Default::default()
        });
        assert_eq!(requests.borrow()[0].referrer, "https://example.test/page");

        let container = ContainerKey::new(1, 1, 1.0, 1.0);
        let mut data = Vec::with_capacity(256);
        data.push(b'a');
        let ptr = data.as_ptr();
        let bytes = engine.Context().RetainEncodedImage(data);
        assert_eq!(bytes.as_ptr(), ptr);
        let live = || engine.Context().encoded_images.stats().unwrap().live_bytes;
        let retained = live();
        assert!(retained >= 256);
        let first = engine.Context()
            .DecodeImage(bytes.clone(), "image/png", &container)
            .unwrap();
        assert!(matches!(
            first,
            DecodedImageResource::Bitmap { resource_id: 1, .. }
        ));
        assert_eq!(live(), retained);
        drop(bytes);
        assert_eq!(live(), retained);
        drop(first);
        assert_eq!(live(), 0);

        engine.Context().ObserveImageId(8);
        let next = engine.Context()
            .DecodeImage(b"b".to_vec().into(), "image/png", &container)
            .unwrap();
        assert!(matches!(
            next,
            DecodedImageResource::Bitmap { resource_id: 9, .. }
        ));

        engine.Cancel();
        assert!(!engine.Context().IsActive());
        assert!(engine.Context()
            .DecodeImage(b"c".to_vec().into(), "image/png", &container)
            .is_err());
    }

    #[test]
    fn identical_get_subresources_share_one_transport_operation() {
        let requests = Rc::new(RefCell::new(Vec::new()));
        let engine = ResourceFetcher::new(
            Rc::new(RefCell::new(ReadyLoader(requests.clone()))),
            "https://example.test/page".into(),
        );
        let request = URLRequest {
            url: "https://example.test/shared.css".into(),
            destination: loader_network::RequestDestination::kStyleSheet,
            ..Default::default()
        };
        let mut first = engine.Start(request.clone());
        let mut second = engine.Start(request.clone());
        let mut withdrawn = engine.Start(request);
        withdrawn.Cancel();
        assert_eq!(withdrawn.Status(), crate::ResourceLoadStatus::kCancelled);
        assert!(withdrawn.TakeResult().error.contains("cancelled"));

        assert_eq!(requests.borrow().len(), 1);
        assert!(first.Poll());
        assert!(second.Poll());
        assert_eq!(first.TakeResult().response.unwrap().body, b"shared");
        assert_eq!(second.TakeResult().response.unwrap().body, b"shared");
    }

    #[test]
    fn policy_normalization_is_shared_by_requests_cache_queries_and_streams() {
        let requests = Rc::new(RefCell::new(Vec::new()));
        let engine = ResourceFetcher::new(
            Rc::new(RefCell::new(ReadyLoader(requests.clone()))),
            "https://user:secret@example.test/private?q=1#fragment".into(),
        );
        let request = URLRequest {
            url: "https://other.test/image.png".into(),
            destination: loader_network::RequestDestination::kImage,
            ..Default::default()
        };
        let mut first = engine.Start(request.clone());
        assert_eq!(requests.borrow()[0].referrer, "https://example.test/");
        assert!(first.Poll());
        assert!(engine.HasLoaded(request.clone()));
        engine.Context().SetReferrerPolicy(ReferrerPolicy::NoReferrer);
        assert!(!engine.HasLoaded(request.clone()));
        let mut omitted = engine.Start(request.clone());
        assert!(omitted.Poll());
        assert_eq!(requests.borrow()[1].referrer, "");
        assert!(engine.HasLoaded(request.clone()));
        let explicit_omit = URLRequest {
            referrer_policy: Some(ReferrerPolicy::NoReferrer),
            headers: vec![("Referer".into(), "https://must-not-leak.test/".into())],
            ..request.clone()
        };
        engine.Context().SetReferrerPolicy(ReferrerPolicy::UnsafeUrl);
        assert!(engine.HasLoaded(explicit_omit.clone()));
        let _same = engine.Start(explicit_omit.clone());
        assert_eq!(requests.borrow().len(), 2);
        let _stream = engine.StartStream(explicit_omit).unwrap();
        assert_eq!(requests.borrow().last().unwrap().referrer, "");
        assert!(requests.borrow().last().unwrap().headers.is_empty());
    }
}
