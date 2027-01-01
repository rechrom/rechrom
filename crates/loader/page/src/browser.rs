//! Page assembly. The host resolves a missing transport using its network
//! settings and resource observer. No request can run until binding finishes.
use crate::{
    page_decode_engine, page_resource_fetch_engine, IPageLoaderEngine, PageLoadServices,
    PageLoading,
};
use decode_contracts::{DecodeServices, IDecodeEngine};
use resources::{IResourceFetchEngine, ResourceFetchContext};
use frame::{FrameAttachmentEngine, IFrameAttachmentEngine};
use url_loader::URLLoader;
use xhr_contracts::XMLHttpRequestTransport;
use std::{cell::RefCell, io, rc::Rc};

pub struct BrowserLoader {
    frames: Box<dyn IFrameAttachmentEngine>,
    fetcher: Box<dyn IResourceFetchEngine>,
    decoder: Box<dyn IDecodeEngine>,
    transport: Option<Rc<RefCell<dyn URLLoader>>>,
    xhr: Option<Box<dyn XMLHttpRequestTransport>>,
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
            xhr: None,
        }
    }

    /// Install one script transport for this Page's Windows. The service is
    /// responsible for its own network policy, cookie access and observation.
    /// Document loading and worker transports retain their own selections.
    pub fn with_xhr(mut self, xhr: Box<dyn XMLHttpRequestTransport>) -> Self {
        self.xhr = Some(xhr);
        self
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

    fn take_xhr(&mut self) -> Option<Box<dyn XMLHttpRequestTransport>> {
        self.xhr.take()
    }

    fn bitmap_types(&self) -> Option<&'static [&'static str]> {
        self.decoder.Query().BitmapTypes()
    }

    fn start(self: Box<Self>, services: PageLoadServices) -> io::Result<PageLoading> {
        let Self {
            frames,
            mut fetcher,
            mut decoder,
            transport,
            xhr: _,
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
