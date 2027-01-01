//! Record real request and teardown calls without retaining any fetch engine.
use loader::{
    document_loader::ResourceLoader,
    fetch::{
        IResourceFetchEngine, RawResource, ResourceFetchContext,
        ResourceLoadEventPolicy, ResourceMemoryDiagnostics, TextTrackResource,
        TextTrackResourceClient,
    },
    network::{URLRequest, URLStreamOperation, URLWakeCallback},
};
use std::{
    cell::{Cell, RefCell},
    io,
    rc::{Rc, Weak},
    sync::{atomic::AtomicBool, Arc},
};

#[derive(Default)]
pub(crate) struct Fetches {
    pub reject: Cell<bool>,
    pub streams: RefCell<Vec<Arc<AtomicBool>>>,
    pub sheets: RefCell<Vec<Arc<AtomicBool>>>,
    pub detached: RefCell<Vec<Arc<AtomicBool>>>,
    pub created: Cell<usize>,
    pub dropped: Cell<usize>,
}

pub(super) fn observe(calls: Rc<Fetches>) -> Box<dyn IResourceFetchEngine> {
    Box::new(ObservedFetch::new(Rc::from(crate::page_resource_fetch_engine()), calls))
}

struct ObservedFetch {
    inner: Rc<dyn IResourceFetchEngine>,
    calls: Rc<Fetches>,
}

impl ObservedFetch {
    fn new(inner: Rc<dyn IResourceFetchEngine>, calls: Rc<Fetches>) -> Self {
        calls.created.set(calls.created.get() + 1);
        Self { inner, calls }
    }
}
impl Drop for ObservedFetch {
    fn drop(&mut self) {
        self.calls.dropped.set(self.calls.dropped.get() + 1);
    }
}
impl IResourceFetchEngine for ObservedFetch {
    fn BindContext(&mut self, context: ResourceFetchContext) -> io::Result<()> {
        assert_eq!(context.BitmapTypes(), &["image/x-loader-observer"]);
        Rc::get_mut(&mut self.inner).unwrap().BindContext(context)
    }

    fn Context(&self) -> &ResourceFetchContext {
        self.inner.Context()
    }
    fn ForDocument(&self, url: String) -> Rc<dyn IResourceFetchEngine> {
        let next = self.inner.ForDocument(url);
        assert!(!Arc::ptr_eq(
            &self.Context().FetchContextDetachedState(),
            &next.Context().FetchContextDetachedState()
        ));
        assert_eq!(next.Context().BitmapTypes(), &["image/x-loader-observer"]);
        assert!(next.Context().IsActive());
        Rc::new(Self::new(next, self.calls.clone()))
    }
    fn StartStream(&self, request: URLRequest) -> io::Result<Box<dyn URLStreamOperation>> {
        self.calls
            .streams
            .borrow_mut()
            .push(self.Context().FetchContextDetachedState());
        if self.calls.reject.replace(false) {
            return Err(io::Error::other("stream rejected"));
        }
        self.inner.StartStream(request)
    }
    fn StartWithLoadEventPolicy(
        &self,
        request: URLRequest,
        policy: ResourceLoadEventPolicy,
    ) -> ResourceLoader {
        if request.destination == loader::network::RequestDestination::kStyleSheet {
            self.calls
                .sheets
                .borrow_mut()
                .push(self.Context().FetchContextDetachedState());
        }
        self.inner.StartWithLoadEventPolicy(request, policy)
    }
    fn HasLoaded(&self, request: URLRequest) -> bool {
        self.inner.HasLoaded(request)
    }
    fn ReloadImageWithLoadEventPolicy(
        &self,
        request: URLRequest,
        policy: ResourceLoadEventPolicy,
    ) -> ResourceLoader {
        self.inner.ReloadImageWithLoadEventPolicy(request, policy)
    }
    fn RemoveURLFromMemoryCache(&self, url: &str) {
        self.inner.RemoveURLFromMemoryCache(url)
    }
    fn RemoveImageFromMemoryCache(&self, resource: &ResourceLoader) {
        self.inner.RemoveImageFromMemoryCache(resource)
    }
    fn FetchRaw(&self, request: URLRequest) -> RawResource {
        self.inner.FetchRaw(request)
    }
    fn FetchTextTrack(
        &self,
        request: URLRequest,
        client: Weak<dyn TextTrackResourceClient>,
    ) -> Rc<TextTrackResource> {
        self.inner.FetchTextTrack(request, client)
    }
    fn HasPendingRawResources(&self) -> bool {
        self.inner.HasPendingRawResources()
    }
    fn PollRawResources(&self) -> usize {
        self.inner.PollRawResources()
    }
    fn SetWakeCallback(&self, callback: URLWakeCallback) {
        self.inner.SetWakeCallback(callback)
    }
    fn BlockingRequestCount(&self) -> usize {
        self.inner.BlockingRequestCount()
    }
    fn IsInRequestResource(&self) -> bool {
        self.inner.IsInRequestResource()
    }
    fn MemoryDiagnostics(&self) -> ResourceMemoryDiagnostics {
        self.inner.MemoryDiagnostics()
    }
    fn StopFetching(&self) -> io::Result<()> {
        self.inner.StopFetching()
    }
    fn ClearFetchContext(self: Rc<Self>) -> io::Result<()> {
        let flag = self.Context().FetchContextDetachedState();
        self.inner.clone().ClearFetchContext()?;
        assert!(flag.load(std::sync::atomic::Ordering::Acquire));
        self.calls.detached.borrow_mut().push(flag);
        Ok(())
    }
    fn Cancel(&self) {
        self.inner.Cancel()
    }
}
