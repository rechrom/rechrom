//! Document-scoped services for a group of transfers.
use crate::{timing::ResourceTimingReporter, ResourceLoader, ResourceTimingContext};
use memory_allocator::MemoryAllocator;
use std::{cell::RefCell, rc::Rc};
use url_loader::{URLLoader, URLRequest, URLWakeCallback};

pub struct LoadContext {
    loader: Rc<RefCell<dyn URLLoader>>,
    blob_loader: RefCell<Option<Rc<RefCell<dyn URLLoader>>>>,
    pub(crate) response_bodies: MemoryAllocator,
    pub(crate) resource_timing: Rc<ResourceTimingReporter>,
    wake_callback: RefCell<Option<URLWakeCallback>>,
}

impl LoadContext {
    pub fn new(loader: Rc<RefCell<dyn URLLoader>>, response_bodies: MemoryAllocator) -> Self {
        Self {
            loader,
            response_bodies,
            blob_loader: RefCell::default(),
            resource_timing: Rc::default(),
            wake_callback: RefCell::default(),
        }
    }

    /// A replacement inherits the Page's transport and wake target. No
    /// retained transfer may report timing to the replacement Document.
    pub fn ForDocument(&self) -> Self {
        Self {
            loader: self.loader.clone(),
            response_bodies: self.response_bodies.clone(),
            blob_loader: RefCell::default(),
            resource_timing: Rc::default(),
            wake_callback: RefCell::new(self.WakeCallback()),
        }
    }

    // LoaderFactoryForFrame::CreateURLLoader (loader_factory_for_frame.cc:
    // 177-202). This endpoint belongs to the committed Window. ForDocument
    // shares the network transport, never the previous Window's URL store.
    pub fn SetBlobURLLoaderFactory(&self, factory: Rc<RefCell<dyn URLLoader>>) {
        self.blob_loader.replace(Some(factory));
    }

    pub fn LoaderForRequest(&self, request: &URLRequest) -> Rc<RefCell<dyn URLLoader>> {
        if request.url.starts_with("blob:") {
            if let Some(factory) = self.blob_loader.borrow().as_ref() {
                return factory.clone();
            }
        }
        self.Transport()
    }

    pub fn Transport(&self) -> Rc<RefCell<dyn URLLoader>> {
        self.loader.clone()
    }

    pub fn SetTimingContext(&self, context: Option<Rc<dyn ResourceTimingContext>>) {
        self.resource_timing.SetContext(context);
    }

    pub fn SetWakeCallback(&self, callback: URLWakeCallback) {
        *self.wake_callback.borrow_mut() = Some(callback);
    }

    pub fn WakeCallback(&self) -> Option<URLWakeCallback> {
        self.wake_callback.borrow().clone()
    }

    /// Raw requests publish their identity before the engine reserves quota.
    pub fn PrepareRawLoad(&self, request: &URLRequest) -> ResourceLoader {
        ResourceLoader::PrepareIn(request, self.response_bodies.clone())
    }
}
