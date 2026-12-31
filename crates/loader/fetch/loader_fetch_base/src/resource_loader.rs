#![allow(non_snake_case)]

//! One resource request and its terminal result. The URL backend supplies bytes;
//! the resource owner decides how to decode, apply and schedule those bytes.

use std::sync::atomic::{AtomicU64, Ordering};
use memory_allocator::MemoryAllocator;
use std::thread;
use std::time::Duration;
use std::{
    cell::RefCell,
    io,
    rc::{Rc, Weak},
};
use loader_network_base::{URLLoadOperation, URLLoader, URLRequest, URLResponse};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceLoadStatus {
    kLoading,
    kComplete,
    kFailed,
    kCancelled,
    kNotStarted,
}

#[derive(Clone, Default)]
pub struct ResourceLoadResult {
    pub response: Option<URLResponse>,
    pub error: String,
}

pub(crate) struct SharedResourceLoad {
    identity: u64,
    // One strong lease per live client. Fetcher sets, cache entries and
    // temporary control handles own the load without becoming clients.
    clients: Weak<()>,
    media_info: Option<Rc<crate::media_resource_info::MediaResourceInfo>>,
    request: Option<std::sync::Arc<URLRequest>>,
    operation: Option<Box<dyn URLLoadOperation>>,
    // The shared resource owns the encoded bytes once. The result holds
    // the response head. TakeResult gives clients independent body copies.
    result: ResourceLoadResult,
    body: Vec<u8, MemoryAllocator>,
    status: ResourceLoadStatus,
    fetcher_membership: Option<crate::fetcher_lifecycle::LoaderMembership>,
    cancellation_clients: Vec<Weak<dyn crate::ResourceCancellationClient>>,
    is_link_preload: bool,
    /// ResourceFetcher's resource_timing_info_map_ entry of this load
    /// (taken when the load finishes or fails).
    timing: Option<crate::resource_timing::PendingResourceTimingInfo>,
}

static NEXT_RESOURCE_LOAD_IDENTITY: AtomicU64 = AtomicU64::new(1);

pub(crate) fn NextResourceLoadIdentity() -> u64 {
    let identity = NEXT_RESOURCE_LOAD_IDENTITY.fetch_add(1, Ordering::Relaxed);
    assert_ne!(identity, 0, "resource load identity exhausted");
    identity
}

pub struct ResourceLoader {
    shared: Rc<RefCell<SharedResourceLoad>>,
    client: Option<Rc<()>>,
    cancelled: bool,
    took_result: bool,
}

/// A cache or membership reference to the original transfer. Retaining it
/// never adds a client or keeps the last client's request alive.
#[derive(Clone)]
pub struct ResourceLoadHandle(pub(crate) Rc<RefCell<SharedResourceLoad>>);

impl ResourceLoadHandle {
    pub fn MemoryUsage(&self) -> (bool, usize) {
        let load = self.0.borrow();
        (load.status == ResourceLoadStatus::kLoading, load.body.capacity())
    }

    pub fn Status(&self) -> ResourceLoadStatus {
        self.0.borrow().status
    }

    pub fn Matches(&self, resource: &ResourceLoader) -> bool {
        Rc::ptr_eq(&self.0, &resource.shared)
    }

    pub fn Cancel(&self) {
        ResourceLoader::CancelShared(&self.0);
    }

    pub fn ForFetcher(self) -> ResourceLoader {
        ResourceLoader::ForFetcher(self.0)
    }

    /// Attach a new consumer only after the engine has decided to reuse
    /// this request. A regular fetch can promote an earlier link preload.
    pub fn Reuse(self, request: &URLRequest, policy: crate::ResourceLoadEventPolicy) -> ResourceLoader {
        let mut resource = ResourceLoader::FromShared(self.0);
        resource.SetScheduling(request);
        if policy.BlocksLoad(request) {
            resource.PromoteToBlocking();
        }
        resource
    }
}

impl ResourceLoader {
    pub(crate) fn Prepare(request: &URLRequest) -> Self {
        Self::PrepareIn(request, MemoryAllocator::default())
    }

    pub(crate) fn PrepareIn(request: &URLRequest, owner: MemoryAllocator) -> Self {
        let request = std::sync::Arc::new(request.clone());
        let media_info = Rc::new(crate::media_resource_info::MediaResourceInfo::new(
            request.clone(),
        ));
        Self::FromShared(Rc::new(RefCell::new(SharedResourceLoad {
            identity: NextResourceLoadIdentity(),
            clients: Weak::new(),
            media_info: Some(media_info),
            request: Some(request),
            operation: None,
            body: Vec::new_in(owner),
            result: ResourceLoadResult::default(),
            status: ResourceLoadStatus::kNotStarted,
            fetcher_membership: None,
            cancellation_clients: Vec::new(),
            is_link_preload: false,
            timing: None,
        })))
    }
    /// ResourceFetcher::StorePerformanceTimingInitiatorInformation
    /// (resource_fetcher.cc:1832-1844) for this load, before it starts.
    pub(crate) fn StorePerformanceTimingInitiatorInformation(
        &self,
        reporter: &Rc<crate::resource_timing::ResourceTimingReporter>,
        request: &URLRequest,
    ) {
        self.shared.borrow_mut().timing =
            crate::resource_timing::PendingResourceTimingInfo::Store(reporter, request);
    }
    pub(crate) fn StartPrepared(&mut self, loader: &mut dyn URLLoader, request: &URLRequest) {
        assert_eq!(self.Status(), ResourceLoadStatus::kNotStarted);
        let operation = if request.fetch.as_ref().is_some_and(|fetch| fetch.keepalive) {
            loader.LoadKeepalive(request)
        } else {
            loader.Load(request)
        };
        let mut shared = self.shared.borrow_mut();
        match operation {
            Ok(operation) => {
                shared.operation = Some(operation);
                shared.status = ResourceLoadStatus::kLoading;
            }
            Err(error) => {
                shared.result.error = error.to_string();
                shared.status = ResourceLoadStatus::kFailed;
            }
        }
        let failed = shared.status == ResourceLoadStatus::kFailed;
        drop(shared);
        if failed {
            self.RemoveFetcherMembership();
        }
    }
    pub fn DetachForKeepalive(&mut self) -> io::Result<()> {
        let operation = {
            let mut shared = self.shared.borrow_mut();
            if shared.status != ResourceLoadStatus::kLoading {
                return Ok(());
            }
            if let Some(operation) = shared.operation.as_mut() {
                operation.DetachForKeepalive()?;
            }
            shared.status = ResourceLoadStatus::kCancelled;
            shared.result.error = "resource load cancelled".into();
            shared.operation.take()
        };
        self.RemoveFetcherMembership();
        drop(operation);
        Ok(())
    }
    pub(crate) fn FailPrepared(&mut self, error: &str) {
        let mut shared = self.shared.borrow_mut();
        assert_eq!(shared.status, ResourceLoadStatus::kNotStarted);
        shared.status = ResourceLoadStatus::kFailed;
        shared.result.error = error.into();
    }
    pub fn Start(loader: &mut dyn URLLoader, request: &URLRequest) -> Self {
        let mut resource = Self::Prepare(request);
        resource.StartPrepared(loader, request);
        resource
    }

    pub fn Failed(error: impl ToString) -> Self {
        Self::FromShared(Rc::new(RefCell::new(SharedResourceLoad {
            identity: NextResourceLoadIdentity(),
            clients: Weak::new(),
            media_info: None,
            request: None,
            operation: None,
            body: Vec::new_in(MemoryAllocator::default()),
            result: ResourceLoadResult {
                response: None,
                error: error.to_string(),
            },
            status: ResourceLoadStatus::kFailed,
            fetcher_membership: None,
            cancellation_clients: Vec::new(),
            is_link_preload: false,
            timing: None,
        })))
    }

    pub(crate) fn FromShared(shared: Rc<RefCell<SharedResourceLoad>>) -> Self {
        let client = {
            let mut load = shared.borrow_mut();
            load.clients.upgrade().unwrap_or_else(|| {
                let client = Rc::new(());
                load.clients = Rc::downgrade(&client);
                client
            })
        };
        Self { client: Some(client), ..Self::ForFetcher(shared) }
    }

    pub(crate) fn ForFetcher(shared: Rc<RefCell<SharedResourceLoad>>) -> Self {
        Self {
            shared,
            client: None,
            cancelled: false,
            took_result: false,
        }
    }

    pub fn Handle(&self) -> ResourceLoadHandle {
        ResourceLoadHandle(self.Shared())
    }

    pub(crate) fn Shared(&self) -> Rc<RefCell<SharedResourceLoad>> {
        self.shared.clone()
    }

    /// Stable identity of the underlying byte transfer. Independent handles
    /// returned for a coalesced request retain the same identity, allowing a
    /// format owner to share derived immutable data without keying it by URL.
    pub fn Request(&self) -> Option<std::sync::Arc<URLRequest>> {
        self.shared.borrow().request.clone()
    }
    /// The original transport's typed access-check result survives its string
    /// diagnostic and decode boundary; ImageLoader must not infer it from text.
    pub fn AccessCheckFailed(&self) -> bool {
        self.Request()
            .and_then(|request| {
                request.fetch.as_ref().map(|fetch| {
                    fetch
                        .access_check_failed
                        .load(std::sync::atomic::Ordering::Acquire)
                })
            })
            .unwrap_or(false)
    }
    pub fn Identity(&self) -> u64 {
        self.shared.borrow().identity
    }

    pub(crate) fn CancelShared(shared: &Rc<RefCell<SharedResourceLoad>>) -> bool {
        let (operation, membership) = {
            let mut shared = shared.borrow_mut();
            if !matches!(
                shared.status,
                ResourceLoadStatus::kLoading | ResourceLoadStatus::kNotStarted
            ) {
                return false;
            }
            shared.status = ResourceLoadStatus::kCancelled;
            shared.result.error = "resource load cancelled".into();
            (shared.operation.take(), shared.fetcher_membership.take())
        };
        if let Some(membership) = membership {
            membership.Remove();
        }
        drop(operation);
        true
    }
    pub(crate) fn BindFetcherMembership(
        &self,
        membership: crate::fetcher_lifecycle::LoaderMembership,
    ) {
        assert!(
            self.shared.borrow().fetcher_membership.is_none(),
            "one source loader set membership"
        );
        self.shared.borrow_mut().fetcher_membership = Some(membership);
    }
    pub(crate) fn MarkLinkPreload(&self) {
        self.shared.borrow_mut().is_link_preload = true;
    }
    pub(crate) fn PromoteToBlocking(&self) {
        // ResourceFetcher::MakePreloadedResourceBlockIfNeeded cc1160-1172.
        if !self.shared.borrow().is_link_preload {
            return;
        }
        let membership = self.shared.borrow_mut().fetcher_membership.take();
        if let Some(mut membership) = membership {
            membership.PromoteToBlocking(self.shared.clone());
            self.shared.borrow_mut().fetcher_membership = Some(membership);
        }
    }
    fn RemoveFetcherMembership(&self) {
        let membership = self.shared.borrow_mut().fetcher_membership.take();
        if let Some(membership) = membership {
            membership.Remove();
        }
    }
    pub fn RegisterCancellationClient(&self, client: &Rc<dyn crate::ResourceCancellationClient>) {
        let mut shared = self.shared.borrow_mut();
        let weak = Rc::downgrade(client);
        shared
            .cancellation_clients
            .retain(|client| client.strong_count() != 0);
        if !shared
            .cancellation_clients
            .iter()
            .any(|client| Weak::ptr_eq(client, &weak))
        {
            shared.cancellation_clients.push(weak);
        }
    }
    pub fn UnregisterCancellationClient(&self, client: &Rc<dyn crate::ResourceCancellationClient>) {
        let weak = Rc::downgrade(client);
        self.shared
            .borrow_mut()
            .cancellation_clients
            .retain(|client| !Weak::ptr_eq(client, &weak));
    }
    /// Called after cancellation and quota accounting, before notifying the
    /// resource observer. Clients can reenter the fetcher during delivery.
    fn NotifyCancellationClients(&self) {
        let (identity, request, clients) = {
            let shared = self.shared.borrow();
            (
                shared.identity,
                shared.request.clone(),
                shared.cancellation_clients.clone(),
            )
        };
        let Some(request) = request else {
            return;
        };
        for weak in clients {
            if !self
                .shared
                .borrow()
                .cancellation_clients
                .iter()
                .any(|client| Weak::ptr_eq(client, &weak))
            {
                continue;
            }
            if let Some(client) = weak.upgrade() {
                client.ResourceCancelled(identity, &request);
            }
        }
    }
    pub(crate) fn IsKeepalive(&self) -> bool {
        self.Request()
            .is_some_and(|request| request.fetch.as_ref().is_some_and(|fetch| fetch.keepalive))
    }
    /// ResourceFetcher::StopFetchingInternal (resource_fetcher.cc:3172-3201).
    /// Stop the original transfer. Retire the engine's entry and quota before
    /// any cancellation client can reenter it. Terminal resources do neither.
    pub fn StopForFetcher(&mut self, retire: impl FnOnce(u64)) -> io::Result<bool> {
        if !self.IsKeepalive() {
            if !Self::CancelShared(&self.shared) {
                return Ok(false);
            }
        } else if self.shared.borrow().status != ResourceLoadStatus::kLoading {
            return Ok(false);
        } else if foundation::blink_features::KeepAliveInBrowserMigrationEnabled() {
            // Only detach the renderer. The network owner keeps the transfer.
            self.DetachForKeepalive()?;
        } else {
            self.CancelKeepalive()?;
        }
        retire(self.Identity());
        self.NotifyCancellationClients();
        Ok(true)
    }

    pub fn ShouldBeKeptAliveWhenDetached(&self) -> io::Result<bool> {
        if foundation::blink_features::KeepAliveInBrowserMigrationEnabled() || !self.IsKeepalive() {
            return Ok(false);
        }
        let shared = self.shared.borrow();
        if shared.result.response.is_some() {
            return Ok(false);
        }
        if shared.status == ResourceLoadStatus::kNotStarted {
            return Ok(true);
        }
        let started = shared
            .operation
            .as_ref()
            .and_then(|operation| operation.HasResponseStarted())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::Unsupported,
                    "renderer keepalive requires actual response-header receipt",
                )
            })?;
        Ok(!started)
    }
    pub(crate) fn CancelKeepalive(&mut self) -> io::Result<()> {
        let operation = {
            let mut shared = self.shared.borrow_mut();
            if shared.status != ResourceLoadStatus::kLoading {
                return Ok(());
            }
            if let Some(operation) = shared.operation.as_mut() {
                operation.CancelKeepalive()?;
            }
            shared.status = ResourceLoadStatus::kCancelled;
            shared.result.error = "resource load cancelled".into();
            shared.operation.take()
        };
        self.RemoveFetcherMembership();
        drop(operation);
        Ok(())
    }

    pub(crate) fn Error(&self) -> String {
        self.shared.borrow().result.error.clone()
    }
    pub fn Status(&self) -> ResourceLoadStatus {
        if self.cancelled {
            ResourceLoadStatus::kCancelled
        } else {
            self.shared.borrow().status
        }
    }

    pub fn TakeResult(&mut self) -> ResourceLoadResult {
        if self.took_result {
            return ResourceLoadResult::default();
        }
        self.took_result = true;
        if self.cancelled {
            return ResourceLoadResult {
                response: None,
                error: "resource load cancelled".into(),
            };
        }
        let shared = self.shared.borrow();
        let mut result = shared.result.clone();
        if let Some(response) = &mut result.response {
            response.body = shared.body.to_vec();
        }
        result
    }

    pub fn Poll(&mut self) -> bool {
        if self.cancelled {
            return true;
        }
        let mut shared = self.shared.borrow_mut();
        if shared.status == ResourceLoadStatus::kNotStarted {
            return false;
        }
        if shared.status != ResourceLoadStatus::kLoading {
            return true;
        }
        let mut http_error_facts = None;
        let response_end = match shared
            .operation
            .as_mut()
            .expect("loading operation exists")
            .Poll()
        {
            Ok(None) => return false,
            Ok(Some(mut response)) => {
                if let Some(info) = &shared.media_info {
                    info.ResponseReceived(&response);
                }
                let response_end = response.response_end;
                // ResourceLoader::DidReceiveResponse (resource_loader.cc:
                // 1020-1024): an HTTP status >= 400 is a load error,
                // ResourceError::HttpError, unless the resource
                // ShouldIgnoreHTTPStatusCodeErrors (resource.h:203).
                let ignores_status = shared
                    .request
                    .as_ref()
                    .is_none_or(|request| ShouldIgnoreHTTPStatusCodeErrors(request.destination));
                if response.status_code >= 400 && !ignores_status {
                    // The failure's only report is the network-source console
                    // error FrameConsole::ReportResourceResponseReceived
                    // (frame_console.cc:102-119) adds for the response:
                    // ResourceError::HttpError is a cancellation
                    // (resource_error.cc:91-95), which
                    // FrameConsole::DidFailLoading (frame_console.cc:125)
                    // does not report. Gap: URLResponse carries no
                    // HttpStatusText, so the parentheses stay empty, as they
                    // are for every HTTP/2 and HTTP/3 response.
                    shared.result.error = format!(
                        "Failed to load resource: the server responded with a status of {} ()",
                        response.status_code
                    );
                    // The timing entry below still reports the response's
                    // status (HandleLoaderError keeps the received response).
                    http_error_facts = Some((
                        u16::try_from(response.status_code).unwrap_or(0),
                        response.mime_type.to_string(),
                        response.body.len() as u64,
                    ));
                    shared.status = ResourceLoadStatus::kFailed;
                } else {
                    shared.body = shared.body.allocator().adopt_vec(std::mem::take(&mut response.body));
                    shared.result.response = Some(response);
                    shared.status = ResourceLoadStatus::kComplete;
                }
                response_end
            }
            Err(error) => {
                shared.result.error = error.to_string();
                shared.status = ResourceLoadStatus::kFailed;
                None
            }
        };
        let failed = shared.status == ResourceLoadStatus::kFailed;
        let response_facts = shared.result.response.as_ref().map(|response| {
            (u16::try_from(response.status_code).unwrap_or(0), response.mime_type.to_string(), shared.body.len() as u64)
        }).or(http_error_facts);
        let timing = shared.timing.take().zip(shared.request.clone());
        let operation = shared.operation.take();
        drop(shared);
        self.RemoveFetcherMembership();
        drop(operation);
        // HandleLoaderFinish / HandleLoaderError (resource_fetcher.cc:
        // 2628-2633, 2690-2700): the load's resource timing entry, ending
        // at the network's response end when the transport recorded it.
        if let Some((timing, request)) = timing {
            timing.PopulateAndAdd(
                &request,
                response_end.unwrap_or_else(std::time::Instant::now),
                failed,
                response_facts,
            );
        }
        true
    }

    pub(crate) fn SetScheduling(&mut self, request: &loader_network_base::URLRequest) {
        if let Some(operation) = self.shared.borrow_mut().operation.as_mut() {
            operation.SetScheduling(request.destination, request.defer, request.script_type);
        }
    }

    pub fn MediaResourceInfo(
        &self,
    ) -> Option<Rc<dyn image_resource::media_timing::ImageResourceInfo>> {
        self.shared
            .borrow()
            .media_info
            .as_ref()
            .map(|info| info.clone() as Rc<dyn image_resource::media_timing::ImageResourceInfo>)
    }
    pub fn SetPriority(&mut self, priority: loader_network_base::ResourceLoadPriority) {
        let mut shared = self.shared.borrow_mut();
        if let Some(info) = &shared.media_info {
            info.SetPriority(priority);
        }
        if let Some(operation) = shared.operation.as_mut() {
            operation.SetPriority(priority);
        }
    }

    pub fn SetWakeCallback(&mut self, callback: loader_network_base::URLWakeCallback) {
        if self.cancelled {
            return;
        }
        let mut shared = self.shared.borrow_mut();
        if let Some(operation) = shared.operation.as_mut() {
            operation.SetWakeCallback(callback);
        }
    }

    pub fn Cancel(&mut self) {
        // Resource::AllClientsAndObserversRemoved (resource.cc:788-807)
        // and ResourceLoader::CancelTimerFired (resource_loader.cc:478-493).
        // Explicit withdrawal is synchronous here. Do not count a cache
        // reference or a loader-set snapshot as a remaining consumer.
        if !matches!(
            self.Status(),
            ResourceLoadStatus::kLoading | ResourceLoadStatus::kNotStarted
        ) {
            return;
        }
        let Some(client) = self.client.take() else { return };
        self.cancelled = true;
        if Rc::strong_count(&client) == 1 {
            Self::CancelShared(&self.shared);
        }
    }
}

/// Resource::ShouldIgnoreHTTPStatusCodeErrors (resource.h:203) of the Blink
/// Resource subclass a destination is fetched as. The base Resource, and so
/// ScriptResource, CSSStyleSheetResource and FontResource, returns false;
/// ImageResource (image_resource.h:105) and RawResource (raw_resource.h:109:
/// fetch, XHR, beacons and TextTrackLoader's text track fetch) return true.
/// Documents and media are not Resources: their owners judge the status.
fn ShouldIgnoreHTTPStatusCodeErrors(destination: loader_network_base::RequestDestination) -> bool {
    use loader_network_base::RequestDestination;
    match destination {
        RequestDestination::kScript | RequestDestination::kStyleSheet | RequestDestination::kFont => {
            false
        }
        RequestDestination::kDocument
        | RequestDestination::kImage
        | RequestDestination::kVideo
        | RequestDestination::kTrack
        | RequestDestination::kFetch
        | RequestDestination::kReport => true,
    }
}

pub fn StartResource(loader: &mut dyn URLLoader, request: &URLRequest) -> ResourceLoader {
    ResourceLoader::Start(loader, request)
}

pub fn AwaitResource(pending: &mut ResourceLoader) -> ResourceLoadResult {
    while !pending.Poll() {
        thread::sleep(Duration::from_millis(1));
    }
    pending.TakeResult()
}

pub fn RequireResponse(result: ResourceLoadResult) -> io::Result<URLResponse> {
    result
        .response
        .ok_or_else(|| io::Error::other(result.error))
}

pub fn LoadResponse(loader: &mut dyn URLLoader, request: &URLRequest) -> io::Result<URLResponse> {
    RequireResponse(AwaitResource(&mut StartResource(loader, request)))
}
