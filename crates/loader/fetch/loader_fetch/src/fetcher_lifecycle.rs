//! ResourceFetcher::StopFetchingInternal and ClearContext.
//! Chromium resource_fetcher.cc:2343-2390, 3172-3201.
use crate::{ResourceFetcher, ResourceLoadStatus};
use loader_fetch_base::{LoaderSet, ResourceLoadHandle};
use std::{io, rc::Rc, sync::atomic::Ordering};

pub(crate) struct RequestResourceScope {
    state: Rc<std::cell::Cell<bool>>,
    previous: bool,
}
impl RequestResourceScope {
    pub(crate) fn new(state: Rc<std::cell::Cell<bool>>) -> Self {
        let previous = state.replace(true);
        Self { state, previous }
    }
}
impl Drop for RequestResourceScope {
    fn drop(&mut self) {
        self.state.set(self.previous);
    }
}
impl ResourceFetcher {
    pub fn BlockingRequestCount(&self) -> usize {
        self.fetcher_loaders.BlockingRequestCount()
    }
    pub fn IsInRequestResource(&self) -> bool {
        self.is_in_request_resource.get()
    }
    pub fn StopFetching(&self) -> io::Result<()> {
        self.StopFetchingInternal(false)
    }
    pub fn StopFetchingIncludingKeepaliveLoaders(&self) -> io::Result<()> {
        self.StopFetchingInternal(true)
    }
    fn StopFetchingInternal(&self, include_keepalive: bool) -> io::Result<()> {
        enum CancelTarget {
            Resource(ResourceLoadHandle),
            Track(Rc<crate::TextTrackResource>),
        }
        // Snapshot ALL original members before invoking the first client.
        let select = |snapshot: Vec<ResourceLoadHandle>| -> io::Result<Vec<_>> {
            let mut selected = Vec::new();
            for shared in snapshot {
                if include_keepalive
                    || !shared
                        .clone()
                        .ForFetcher()
                        .ShouldBeKeptAliveWhenDetached()?
                {
                    selected.push(shared);
                }
            }
            Ok(selected)
        };
        let non_blocking = select(self.fetcher_loaders.Snapshot(LoaderSet::NonBlocking))?;
        let blocking = select(self.fetcher_loaders.Snapshot(LoaderSet::Blocking))?;
        let tracks = self
            .text_track_resources
            .borrow()
            .values()
            .cloned()
            .collect::<Vec<_>>();
        let snapshot = non_blocking
            .into_iter()
            .map(CancelTarget::Resource)
            .chain(tracks.into_iter().map(CancelTarget::Track))
            .chain(blocking.into_iter().map(CancelTarget::Resource))
            .collect::<Vec<_>>();
        for target in snapshot {
            let shared = match target {
                CancelTarget::Resource(shared) => shared,
                CancelTarget::Track(track) => {
                    let identity = track.Identity();
                    let current = self.text_track_resources.borrow().get(&identity).cloned();
                    if current
                        .as_ref()
                        .is_some_and(|current| Rc::ptr_eq(current, &track))
                    {
                        self.text_track_resources.borrow_mut().remove(&identity);
                        track.CancelForFetcher();
                    }
                    continue;
                }
            };
            // A preceding client may synchronously cancel/remove this loader,
            // shut down the document, or start another request. New requests
            // are not added to this source snapshot; ClearContext repeats Stop.
            if !self.fetcher_loaders.Contains(&shared) {
                continue;
            }
            let mut loader = shared.ForFetcher();
            let mut was_raw = false;
            loader.StopForFetcher(|identity| {
                let raw_load = self.raw_loads.borrow_mut().remove(&identity);
                was_raw = raw_load.is_some();
                if let Some(load) = raw_load {
                    self.raw_inflight_bytes.set(
                        self.raw_inflight_bytes
                            .get()
                            .checked_sub(load.bytes)
                            .expect("original keepalive quota"),
                    );
                    if load.fetch.keepalive && !load.fetch.failed.swap(true, Ordering::AcqRel) {
                        load.fetch.metrics.Record(
                            load.fetch.context,
                            loader_network_base::FetchKeepaliveRequestState::Failed,
                            self.context()
                                .FetchContextDetachedState()
                                .load(Ordering::Acquire),
                        );
                    }
                }
            })?;
            // FinishAsError precedes ResourceLoadObserver::DidFailLoading.
            let identity = loader.Identity();
            let observer = self.context().RawResourceObserver();
            if was_raw {
                if let Some(observer) = observer {
                    observer.DidFinishLoading(identity, ResourceLoadStatus::kCancelled);
                }
            }
        }
        Ok(())
    }
    /// ResourceFetcher::ClearContext cc2343-2390. StopFetching must have run
    /// before this point; repeat after detaching because abort callbacks may
    /// have admitted new requests. The network keepalive owner is independent.
    pub fn ClearFetchContext(self: &Rc<Self>) -> io::Result<()> {
        self.context().Detach();
        self.context().SetRawResourceObserver(None);
        self.StopFetching()?;
        if !self.fetcher_loaders.IsEmpty() {
            assert!(
                !foundation::blink_features::KeepAliveInBrowserMigrationEnabled(),
                "only renderer-owned keepalive loaders survive detached StopFetching"
            );
            let runner = self.context().FetcherTaskRunner().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::Unsupported,
                    "renderer keepalive requires the original fetcher task runner",
                )
            })?;
            let poll = self.clone();
            let timeout = self.clone();
            self.fetcher_loaders.WatchKeepalive(
                runner.as_ref(),
                Box::new(move || {
                    poll.PollRawResources();
                    Ok(())
                }),
                Box::new(move || timeout.StopFetchingIncludingKeepaliveLoaders()),
            );
        }
        Ok(())
    }
}
