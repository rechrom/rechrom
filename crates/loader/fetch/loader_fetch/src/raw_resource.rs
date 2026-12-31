//! ResourceFetcher::StartLoad and HandleLoaderFinish. Chromium
//! resource_fetcher.cc:2755-2828, 2582-2612 and 2683-2687.
use crate::{RawResource, ResourceFetcher, ResourceLoadStatus, ResourceLoader};
use loader_network_base::{FetchKeepaliveRequestState, URLRequest};

pub(crate) struct RawLoad {
    pub(crate) loader: ResourceLoader,
    pub(crate) bytes: u32,
    pub(crate) fetch: loader_network_base::NetworkFetchOptions,
}

impl ResourceFetcher {
    pub fn FetchRaw(&self, request: URLRequest) -> RawResource {
        let _request = crate::fetcher_lifecycle::RequestResourceScope::new(
            self.is_in_request_resource.clone(),
        );
        let request = match self.context().PrepareRawRequest(request) {
            Ok(request) => request,
            Err(resource) => return resource,
        };
        let fetch = request.fetch.as_ref().unwrap().clone();
        let mut loader = self.context().PrepareRawLoad(&request);
        let identity = loader.Identity();
        browser_tracing::instant_with_text(
            "resource",
            "RawResourceWillSendRequest",
            &request.url,
            &[
                ("resource_id", identity as f64),
                ("body_bytes", request.body.len() as f64),
                ("keepalive", fetch.keepalive as u8 as f64),
            ],
        );
        let observer = self.context().RawResourceObserver();
        if let Some(observer) = observer {
            observer.WillSendRequest(identity, &request);
        }
        let bytes = if fetch.keepalive {
            let size = u32::try_from(request.body.len())
                .ok()
                .filter(|size| *size <= 65536 - self.raw_inflight_bytes.get());
            let Some(size) = size else {
                return RawResource::RejectPrepared(
                    loader,
                    "keepalive in-flight body exceeds 64 KiB",
                );
            };
            size
        } else {
            0
        };
        self.raw_inflight_bytes
            .set(self.raw_inflight_bytes.get() + bytes);
        if fetch.keepalive {
            fetch
                .metrics
                .Record(fetch.context, FetchKeepaliveRequestState::Started, false);
        }
        // Raw side effects retain one original operation, independently of
        // GET MemoryCache coalescing and of the caller's returned handle.
        self.fetcher_loaders
            .StartRaw(self.context(), &mut loader, &request);
        let handle = RawResource::FromLoader(&loader);
        self.raw_loads.borrow_mut().insert(
            identity,
            RawLoad {
                loader,
                bytes,
                fetch,
            },
        );
        // An already-terminal transport result still belongs to this same
        // Resource; releasing quota never depends on callers retaining handles.
        self.PollRawResources();
        handle
    }
    pub fn HasPendingRawResources(&self) -> bool {
        !self.raw_loads.borrow().is_empty() || !self.text_track_resources.borrow().is_empty()
    }
    pub fn RawResourceInflightBytes(&self) -> u32 {
        self.raw_inflight_bytes.get()
    }
    pub fn PollRawResources(&self) -> usize {
        let mut loads = self.raw_loads.borrow_mut();
        let mut completed = Vec::new();
        loads.retain(|identity, load| {
            if !load.loader.Poll() {
                return true;
            }
            self.raw_inflight_bytes.set(
                self.raw_inflight_bytes
                    .get()
                    .checked_sub(load.bytes)
                    .expect("raw quota ownership"),
            );
            let detached = load
                .fetch
                .context_detached
                .load(std::sync::atomic::Ordering::Acquire);
            if load.fetch.keepalive {
                let status = load.loader.Status();
                if status == ResourceLoadStatus::kComplete
                    && !load
                        .fetch
                        .succeeded
                        .swap(true, std::sync::atomic::Ordering::AcqRel)
                {
                    load.fetch.metrics.Record(
                        load.fetch.context,
                        FetchKeepaliveRequestState::Succeeded,
                        detached,
                    );
                }
                if status == ResourceLoadStatus::kFailed
                    && !load
                        .fetch
                        .failed
                        .swap(true, std::sync::atomic::Ordering::AcqRel)
                {
                    load.fetch.metrics.Record(
                        load.fetch.context,
                        FetchKeepaliveRequestState::Failed,
                        detached,
                    );
                }
            }
            browser_tracing::instant(
                "resource",
                "RawResourceDidFinishLoading",
                &[
                    ("resource_id", *identity as f64),
                    ("status", load.loader.Status() as u8 as f64),
                ],
            );
            completed.push((*identity, load.loader.Status()));
            false
        });
        drop(loads);
        let observer = self.context().RawResourceObserver();
        if let Some(observer) = observer.as_ref() {
            for &(identity, status) in &completed {
                observer.DidFinishLoading(identity, status);
            }
        }
        completed.len() + self.PollTextTrackResources()
    }
}
