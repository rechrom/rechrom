//! A Document's request engine (Blink resource_fetcher.cc:806-879,
//! 1354-1450, 2343-2390, 3172-3201). The parent retains the selected
//! instance through commit. A new navigation selects a fresh document
//! context through that same instance, even when the old one has detached.
use crate::{
    RawResource, ResourceFetchContext, ResourceFetcher, ResourceLoadEventPolicy, ResourceLoader,
    ResourceMemoryDiagnostics, TextTrackResource, TextTrackResourceClient,
};
use loader_network::{URLRequest, URLStreamOperation, URLWakeCallback};
use std::{
    io,
    rc::{Rc, Weak},
};

// Kept: Blink ResourceFetcher. DocumentLoader and its resource clients
// share the same requests, cancellation membership and timing context.
pub trait IResourceFetchEngine: 'static {
    fn Context(&self) -> &ResourceFetchContext;
    /// Preserve shared services and image IDs. Never carry the old document's
    /// URL policy, request handles or cancellation state into the new one.
    fn ForDocument(&self, url: String) -> Rc<dyn IResourceFetchEngine>;

    fn StartStream(&self, request: URLRequest) -> io::Result<Box<dyn URLStreamOperation>>;
    fn Start(&self, request: URLRequest) -> ResourceLoader {
        self.StartWithLoadEventPolicy(request, ResourceLoadEventPolicy::Regular)
    }
    fn StartWithLoadEventPolicy(
        &self,
        request: URLRequest,
        policy: ResourceLoadEventPolicy,
    ) -> ResourceLoader;
    fn HasLoaded(&self, request: URLRequest) -> bool;
    fn ReloadImageWithLoadEventPolicy(
        &self,
        request: URLRequest,
        policy: ResourceLoadEventPolicy,
    ) -> ResourceLoader;
    fn RemoveImageFromMemoryCache(&self, resource: &ResourceLoader);

    fn FetchRaw(&self, request: URLRequest) -> RawResource;
    fn FetchTextTrack(
        &self,
        request: URLRequest,
        client: Weak<dyn TextTrackResourceClient>,
    ) -> Rc<TextTrackResource>;
    fn HasPendingRawResources(&self) -> bool;
    fn PollRawResources(&self) -> usize;

    fn SetWakeCallback(&self, callback: URLWakeCallback);
    fn BlockingRequestCount(&self) -> usize;
    fn IsInRequestResource(&self) -> bool;
    fn MemoryDiagnostics(&self) -> ResourceMemoryDiagnostics;
    fn StopFetching(&self) -> io::Result<()>;
    /// Detached keepalive callbacks may retain the original document engine.
    fn ClearFetchContext(self: Rc<Self>) -> io::Result<()>;
    fn Cancel(&self);
}

pub fn default_resource_fetch_engine(
    context: ResourceFetchContext,
) -> Rc<dyn IResourceFetchEngine> {
    Rc::new(ResourceFetcher::WithContext(context))
}

/// Standalone parsing has no Page to supply decoders or a fetch context.
pub fn resource_fetch_engine_with_transport(
    loader: Rc<std::cell::RefCell<dyn loader_network::URLLoader>>,
    document_url: String,
) -> Rc<dyn IResourceFetchEngine> {
    default_resource_fetch_engine(ResourceFetchContext::new(
        loader,
        Rc::new(crate::decode::DecodeEngine::new()),
        document_url,
        Default::default(),
    ))
}
