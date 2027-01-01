//! A Document's request engine (Blink resource_fetcher.cc:806-879,
//! 1354-1450, 2343-2390, 3172-3201). The parent retains the selected
//! instance through commit. A new navigation selects a fresh document
//! context through that same instance, even when the old one has detached.
use crate::{
    RawResource, ResourceFetchContext, ResourceLoadEventPolicy, ResourceLoader, TextTrackResource,
    TextTrackResourceClient,
};
use image_resource::ImageId;
use url_loader::{URLRequest, URLStreamOperation, URLWakeCallback};
use std::{
    io,
    rc::{Rc, Weak},
};

// Kept: Blink ResourceFetcher. DocumentLoader and its resource clients
// share the same requests, cancellation membership and timing context.
pub trait IResourceFetchEngine: 'static {
    /// The Page binds its initial document before publishing the fetcher.
    /// Subsequent documents use ForDocument on the current instance.
    fn BindContext(&mut self, context: ResourceFetchContext) -> io::Result<()>;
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
    fn RemoveURLFromMemoryCache(&self, url: &str);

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
