//! Page loading owns the shared services. Each LocalFrame attaches after
//! it has an initial DOM and a live client, including newly created children.
use loader_decode_base::DecodeServices;
use loader_fetch_base::IResourceFetchEngine;
use loader_frame_base::IFrameAttachmentEngine;
use loader_network_base::URLLoader;
use memory_allocator::MemoryAllocator;
use std::{cell::RefCell, io, rc::Rc};

/// Supplied after the browser has resolved its network and platform services.
pub struct PageLoadServices {
    pub transport: Rc<RefCell<dyn URLLoader>>,
    pub decode: DecodeServices,
    pub resources: MemoryAllocator,
    pub fonts: MemoryAllocator,
}

/// The first document receives the bound fetcher. The Page retains the
/// frame engine for subsequent attachments. Neither is shared across Pages.
pub struct PageLoading {
    pub fetcher: Rc<dyn IResourceFetchEngine>,
    pub frames: Box<dyn IFrameAttachmentEngine>,
}

// Kept: embedding service for Page loading, default impl in loader.
pub trait IPageLoaderEngine {
    /// None asks the browser context for its configured network transport.
    fn transport(&self) -> Option<Rc<RefCell<dyn URLLoader>>> {
        None
    }

    /// None requests a host bitmap decoder. Some(&[]) deliberately
    /// advertises no formats, even when the host supports bitmap decoding.
    fn bitmap_types(&self) -> Option<&'static [&'static str]> {
        None
    }

    fn start(self: Box<Self>, services: PageLoadServices) -> io::Result<PageLoading>;
}
