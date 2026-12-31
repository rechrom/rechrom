//! Chromium ResourceFetcher.cc:2680-2723,2907-2928,3172-3201;
//! ResourceLoader.cc:490-493,1156-1222,1367-1376. These are the original
//! in-flight loader sets, independently of MemoryCache and returned handles.
use crate::{
    resource_loader::SharedResourceLoad, ResourceFetchContext, ResourceLoadHandle, ResourceLoader,
};
use loader_network_base::URLRequest;
use std::{
    cell::RefCell,
    collections::HashMap,
    io,
    rc::{Rc, Weak},
};

/// FetchParameters::IsLinkPreload and ImageLoadBlockingPolicy remain
/// explicit source inputs; network priority/defer does not imply either.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ResourceLoadEventPolicy {
    Regular,
    LinkPreload,
    ForceNonBlockingImage,
}
impl ResourceLoadEventPolicy {
    pub(crate) fn BlocksLoad(self, request: &URLRequest) -> bool {
        use loader_network_base::RequestDestination as D;
        // Resource::IsLoadEventBlockingResourceType cc1365-1390. Main
        // document bytes use DocumentLoader, not a subresource loader set.
        self == Self::Regular
            && matches!(request.destination, D::kImage | D::kStyleSheet | D::kFont)
    }
}
/// Same freezable task runner used by ResourceFetcher.cc2380-2387. The
/// callback belongs to the fetcher, not to an old Window's script task queue.
pub trait FetcherCancellableTask {
    fn Cancel(&self);
}
pub trait FetcherWakeTask: FetcherCancellableTask {
    fn WakeCallback(&self) -> loader_network_base::URLWakeCallback;
}
pub trait FetcherTaskRunner {
    /// Register a reusable Page resource task. Its Send+Sync wake merely
    /// enqueues; execution never belongs to an old Window/Document task scope.
    fn CreateWakeTask(&self, task: Box<dyn FnMut() -> io::Result<()>>) -> Rc<dyn FetcherWakeTask>;
    fn PostDelayedTask(
        &self,
        delay: std::time::Duration,
        task: Box<dyn FnOnce() -> io::Result<()>>,
    ) -> Rc<dyn FetcherCancellableTask>;
}
/// Resource::FinishAsError's native cancellation client. Delivery is synchronous
/// and occurs after membership/quota removal, with every engine borrow released.
/// The receiver gets values, never a ResourceFetcher/VM/DOM capability.
pub trait ResourceCancellationClient {
    fn ResourceCancelled(&self, resource_id: u64, request: &URLRequest);
}
#[derive(Clone, Copy)]
pub enum LoaderSet {
    Blocking,
    NonBlocking,
}
#[derive(Default)]
pub struct FetcherLoaderSets {
    blocking: RefCell<HashMap<u64, Rc<RefCell<SharedResourceLoad>>>>,
    non_blocking: RefCell<HashMap<u64, Rc<RefCell<SharedResourceLoad>>>>,
    keepalive_timeout: RefCell<Option<Rc<dyn FetcherCancellableTask>>>,
    detached_completion: RefCell<Option<Rc<dyn FetcherWakeTask>>>,
}
pub(crate) struct LoaderMembership {
    owner: Weak<FetcherLoaderSets>,
    set: LoaderSet,
    identity: u64,
}
impl FetcherLoaderSets {
    /// Bind timing and membership before dispatch, even for an operation
    /// that completes immediately. Both cached and uncached requests use this path.
    pub fn Start(
        self: &Rc<Self>,
        context: &ResourceFetchContext,
        request: &URLRequest,
        policy: ResourceLoadEventPolicy,
    ) -> ResourceLoader {
        let mut loader = ResourceLoader::PrepareIn(request, context.response_bodies.clone());
        loader.StorePerformanceTimingInitiatorInformation(&context.resource_timing, request);
        if policy == ResourceLoadEventPolicy::LinkPreload {
            loader.MarkLinkPreload();
        }
        let set = if policy.BlocksLoad(request) {
            LoaderSet::Blocking
        } else {
            LoaderSet::NonBlocking
        };
        self.Dispatch(context, &mut loader, request, set);
        loader
    }

    pub fn StartRaw(
        self: &Rc<Self>,
        context: &ResourceFetchContext,
        loader: &mut ResourceLoader,
        request: &URLRequest,
    ) {
        self.Dispatch(context, loader, request, LoaderSet::NonBlocking);
    }

    fn Dispatch(
        self: &Rc<Self>,
        context: &ResourceFetchContext,
        loader: &mut ResourceLoader,
        request: &URLRequest,
        set: LoaderSet,
    ) {
        self.Add(loader, set);
        loader.StartPrepared(&mut *context.loader.borrow_mut(), request);
        if let Some(wake) = context.WakeCallback() {
            loader.SetWakeCallback(wake);
        }
    }

    fn Add(self: &Rc<Self>, loader: &ResourceLoader, set: LoaderSet) {
        let identity = loader.Identity();
        self.Map(set).borrow_mut().insert(identity, loader.Shared());
        loader.BindFetcherMembership(LoaderMembership {
            owner: Rc::downgrade(self),
            set,
            identity,
        });
    }
    pub fn BlockingRequestCount(&self) -> usize {
        self.blocking.borrow().len()
    }
    fn Map(&self, set: LoaderSet) -> &RefCell<HashMap<u64, Rc<RefCell<SharedResourceLoad>>>> {
        match set {
            LoaderSet::Blocking => &self.blocking,
            LoaderSet::NonBlocking => &self.non_blocking,
        }
    }
    pub fn IsEmpty(&self) -> bool {
        self.blocking.borrow().is_empty() && self.non_blocking.borrow().is_empty()
    }
    fn CancelKeepaliveTimeoutIfEmpty(&self) {
        if self.IsEmpty() {
            let task = self.keepalive_timeout.borrow_mut().take();
            if let Some(task) = task {
                task.Cancel();
            }
            let completion = self.detached_completion.borrow_mut().take();
            if let Some(completion) = completion {
                completion.Cancel();
            }
        }
    }
    pub fn Contains(&self, handle: &ResourceLoadHandle) -> bool {
        let shared = &handle.0;
        let id = handle.clone().ForFetcher().Identity();
        self.non_blocking
            .borrow()
            .get(&id)
            .is_some_and(|actual| Rc::ptr_eq(actual, shared))
            || self
                .blocking
                .borrow()
                .get(&id)
                .is_some_and(|actual| Rc::ptr_eq(actual, shared))
    }
    pub fn Snapshot(&self, set: LoaderSet) -> Vec<ResourceLoadHandle> {
        self.Map(set)
            .borrow()
            .values()
            .cloned()
            .map(ResourceLoadHandle)
            .collect()
    }
}
impl LoaderMembership {
    pub(crate) fn PromoteToBlocking(&mut self, shared: Rc<RefCell<SharedResourceLoad>>) {
        if matches!(self.set, LoaderSet::Blocking) {
            return;
        }
        if let Some(owner) = self.owner.upgrade() {
            let original = owner.non_blocking.borrow_mut().remove(&self.identity);
            if original
                .as_ref()
                .is_some_and(|original| Rc::ptr_eq(original, &shared))
            {
                owner.blocking.borrow_mut().insert(self.identity, shared);
                self.set = LoaderSet::Blocking;
            }
        }
    }
    pub(crate) fn Remove(self) {
        if let Some(owner) = self.owner.upgrade() {
            owner.Map(self.set).borrow_mut().remove(&self.identity);
            owner.CancelKeepaliveTimeoutIfEmpty();
        }
    }
}

impl ResourceFetchContext {
    /// Raw requests publish their identity before the engine reserves quota.
    pub fn PrepareRawLoad(&self, request: &URLRequest) -> ResourceLoader {
        ResourceLoader::PrepareIn(request, self.response_bodies.clone())
    }
}

impl FetcherLoaderSets {
    /// The last loader removes both tasks. Only the selected fetcher knows
    /// how to poll and retire its detached requests.
    pub fn WatchKeepalive(
        &self,
        runner: &dyn FetcherTaskRunner,
        wake_task: Box<dyn FnMut() -> io::Result<()>>,
        timeout_task: Box<dyn FnOnce() -> io::Result<()>>,
    ) {
        if self.detached_completion.borrow().is_none() {
            let completion = runner.CreateWakeTask(wake_task);
            let wake = completion.WakeCallback();
            *self.detached_completion.borrow_mut() = Some(completion);
            for set in [LoaderSet::NonBlocking, LoaderSet::Blocking] {
                for handle in self.Snapshot(set) {
                    handle.ForFetcher().SetWakeCallback(wake.clone());
                }
            }
        }
        if self.keepalive_timeout.borrow().is_none() {
            let task = runner.PostDelayedTask(std::time::Duration::from_secs(30), timeout_task);
            *self.keepalive_timeout.borrow_mut() = Some(task);
        }
    }
}
