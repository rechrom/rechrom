//! Page assembly. The host resolves a missing transport using its network
//! settings and resource observer. No request can run until binding finishes.
use crate::fetch::decode::{DecodeEngine, DecodeServices, IDecodeEngine};
use crate::fetch::{IResourceFetchEngine, ResourceFetchContext, ResourceFetcher};
use crate::network::URLLoader;
use crate::{
    FrameAttachmentEngine, IFrameAttachmentEngine, IPageLoaderEngine, PageLoadServices, PageLoading,
};
use std::{cell::RefCell, io, rc::Rc};

/// Return the initial request engine with its own cache and cancellation
/// membership. BrowserLoader binds its document context at startup.
pub fn page_resource_fetch_engine() -> Box<dyn IResourceFetchEngine> {
    Box::new(ResourceFetcher::default())
}

/// Install selected codecs now and leave the open slots to the Page host.
pub fn page_decode_engine(services: DecodeServices) -> Box<dyn IDecodeEngine> {
    Box::new(DecodeEngine::new(services))
}

pub struct BrowserLoader {
    frames: Box<dyn IFrameAttachmentEngine>,
    fetcher: Box<dyn IResourceFetchEngine>,
    decoder: Box<dyn IDecodeEngine>,
    transport: Option<Rc<RefCell<dyn URLLoader>>>,
}

impl BrowserLoader {
    pub fn new(
        frames: Box<dyn IFrameAttachmentEngine>,
        fetcher: Box<dyn IResourceFetchEngine>,
        decoder: Box<dyn IDecodeEngine>,
        transport: Option<Rc<RefCell<dyn URLLoader>>>,
    ) -> Self {
        Self {
            frames,
            fetcher,
            decoder,
            transport,
        }
    }
}

impl Default for BrowserLoader {
    fn default() -> Self {
        Self::new(
            Box::new(FrameAttachmentEngine::default()),
            page_resource_fetch_engine(),
            page_decode_engine(DecodeServices::default()),
            None,
        )
    }
}

impl IPageLoaderEngine for BrowserLoader {
    fn transport(&self) -> Option<Rc<RefCell<dyn URLLoader>>> {
        self.transport.clone()
    }

    fn bitmap_types(&self) -> Option<&'static [&'static str]> {
        self.decoder.BitmapTypes()
    }

    fn start(self: Box<Self>, services: PageLoadServices) -> io::Result<PageLoading> {
        let Self {
            frames,
            mut fetcher,
            mut decoder,
            transport,
        } = *self;
        decoder.BindServices(services.decode);
        // Blink ResourceFetcher::Create, resource_fetcher.cc:806–879.
        // Transfer the selected decoder once. ForDocument preserves it and
        // the transport while giving each document independent request state.
        let context = ResourceFetchContext::new(
            transport.unwrap_or(services.transport),
            Rc::from(decoder),
            String::new(),
            services.resources,
        )
        .WithFontAllocator(services.fonts);
        fetcher.BindContext(context)?;
        Ok(PageLoading {
            frames,
            fetcher: Rc::from(fetcher),
        })
    }
}
