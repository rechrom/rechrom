//! Page assembly. The host resolves a missing transport using its network
//! settings and resource observer. No request can run until binding finishes.
use crate::{
    page_decode_engine, page_resource_fetch_engine, IPageLoaderEngine, PageLoadServices,
    PageLoading,
};
use loader_decode_base::{DecodeServices, IDecodeEngine};
use loader_fetch_base::{IResourceFetchEngine, ResourceFetchContext};
use loader_frame::{FrameAttachmentEngine, IFrameAttachmentEngine};
use loader_network_base::URLLoader;
use std::{cell::RefCell, io, rc::Rc};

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
