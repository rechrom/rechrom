//! Document-scoped services for a group of transfers.
use crate::{timing::ResourceTimingReporter, ResourceLoader, ResourceTimingContext};
use memory_allocator::MemoryAllocator;
use std::{cell::RefCell, rc::Rc};
use url_loader::{URLLoader, URLRequest, URLWakeCallback};

pub struct LoadContext {
    pub(crate) loader: Rc<RefCell<dyn URLLoader>>,
    pub(crate) response_bodies: MemoryAllocator,
    pub(crate) resource_timing: Rc<ResourceTimingReporter>,
    wake_callback: RefCell<Option<URLWakeCallback>>,
}

impl LoadContext {
    pub fn new(loader: Rc<RefCell<dyn URLLoader>>, response_bodies: MemoryAllocator) -> Self {
        Self {
            loader,
            response_bodies,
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
            resource_timing: Rc::default(),
            wake_callback: RefCell::new(self.WakeCallback()),
        }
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
