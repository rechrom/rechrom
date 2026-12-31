//! Default Page assembly. Only the embedding has the browser context and
//! its per-Page resource observer, so it resolves an absent transport.
use crate::fetch::decode::{default_decode_engine, DecodeServices, IDecodeEngine};
use crate::fetch::{default_resource_fetch_engine, IResourceFetchEngine, ResourceFetchContext};
use crate::network::URLLoader;
use crate::{FrameLoader, IFrameLoaderEngine, IPageLoaderEngine, LocalFrameClient};
use dom::DOM;
use std::{cell::RefCell, rc::Rc};

pub struct BrowserLoader {
    transport: Option<Rc<RefCell<dyn URLLoader>>>,
}

impl BrowserLoader {
    pub fn new(transport: Option<Rc<RefCell<dyn URLLoader>>>) -> Self {
        Self { transport }
    }
}

impl Default for BrowserLoader {
    fn default() -> Self {
        Self::new(None)
    }
}

impl IPageLoaderEngine for BrowserLoader {
    fn transport(self: Rc<Self>) -> Option<Rc<RefCell<dyn URLLoader>>> {
        self.transport.clone()
    }

    fn decoder(&self, services: DecodeServices) -> Rc<dyn IDecodeEngine> {
        default_decode_engine(services)
    }

    fn fetcher(&self, context: ResourceFetchContext) -> Rc<dyn IResourceFetchEngine> {
        default_resource_fetch_engine(context)
    }

    fn attach(
        &self,
        fetcher: Rc<dyn IResourceFetchEngine>,
        owner: Rc<RefCell<DOM>>,
        client: Rc<dyn LocalFrameClient>,
    ) -> Rc<dyn IFrameLoaderEngine> {
        FrameLoader::Init(fetcher, owner, client)
    }
}
