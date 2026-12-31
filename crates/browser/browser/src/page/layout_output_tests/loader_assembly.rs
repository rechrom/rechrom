//! Exercise the public loader assembly while retaining the real frame client,
//! navigation state, parser and resource delivery.
mod document;
mod fetch;
use super::*;
use loader::{
    FrameLoaderQueries, IFrameLoaderEngine, ILoaderEngine, LoaderEffect,
    LoaderMutation, LoaderResourceCompletionScope, LoaderUpdate, ModuleTaskClient,
};
use std::rc::Weak;

#[derive(Default)]
pub(super) struct ObservedLoader {
    pub decoders: Cell<usize>,
    pub bitmap_queries: Rc<Cell<usize>>,
    pub frames: RefCell<Vec<Rc<Calls>>>,
    pub fetches: Rc<fetch::Fetches>,
}

#[derive(Default)]
pub(super) struct Calls {
    pub initialized: Cell<usize>,
    pub starts: Cell<usize>,
    pub replacements: Cell<usize>,
    pub pumps: Cell<usize>,
    pub parsers: RefCell<Vec<dom::Node>>,
    pub reject_parser: Cell<bool>,
    pub about_bodies: RefCell<Vec<String>>,
    pub document_dropped: Cell<bool>,
    pub reject_open: Cell<bool>,
    pub stop_during_update: Cell<bool>,
    pub opens: Cell<usize>,
    pub failures: Cell<usize>,
    pub stops: Cell<usize>,
    pub advances: Cell<usize>,
    pub supplied: Cell<usize>,
    pub resource_replies: Cell<usize>,
    pub dropped: Cell<bool>,
    frame: RefCell<Weak<crate::FrameLoaderEngine>>,
}

struct ObservedBitmap(Rc<Cell<usize>>);

impl ImageDecoder for ObservedBitmap {
    fn SupportedTypes(&self) -> &'static [&'static str] {
        self.0.set(self.0.get() + 1);
        &["image/x-loader-observer"]
    }
    fn Decode(
        &mut self,
        _: &image_decoders::image_decoder::ImageDecodeInput<'_>,
    ) -> io::Result<image_decoders::image_decoder::DecodedImage> {
        Err(io::Error::other("rejected bitmap"))
    }
}

impl PageLoader for ObservedLoader {
    fn decoder(
        &self,
        mut services: loader::fetch::decode::DecodeServices,
    ) -> Rc<dyn loader::fetch::decode::IDecodeEngine> {
        self.decoders.set(self.decoders.get() + 1);
        services.bitmap_decoder = Some(Rc::new(RefCell::new(ObservedBitmap(
            self.bitmap_queries.clone(),
        ))));
        loader::fetch::decode::default_decode_engine(services)
    }

    fn fetcher(&self, context: ResourceFetchContext) -> Rc<dyn IResourceFetchEngine> {
        fetch::observe(context, self.fetches.clone())
    }

    fn attach(
        &self,
        fetcher: Rc<dyn IResourceFetchEngine>,
        owner: Rc<RefCell<DOM>>,
        client: Rc<dyn loader::LocalFrameClient>,
    ) -> Rc<dyn IFrameLoaderEngine> {
        let calls = Rc::new(Calls::default());
        let document = document::ObservedDocument {
            inner: crate::document_loader_with_parser(
                fetcher,
                Rc::new(html_parser::document_parser::DocumentParserEngine::new(
                    Box::new(document::ObservedParser(calls.clone())),
                    Box::new(html_parser::document_parser::XMLParserEngine),
                )),
            ),
            calls: calls.clone(),
        };
        let engine = ObservedEngine {
            inner: crate::loader_engine_with_document(Box::new(document)),
            calls: calls.clone(),
        };
        let frame = crate::FrameLoaderEngine::new(Box::new(engine), owner, client);
        *calls.frame.borrow_mut() = Rc::downgrade(&frame);
        self.frames.borrow_mut().push(calls);
        frame
    }
}

struct ObservedEngine {
    inner: Box<dyn ILoaderEngine>,
    calls: Rc<Calls>,
}

impl Drop for ObservedEngine {
    fn drop(&mut self) {
        self.calls.dropped.set(true);
    }
}

impl ILoaderEngine for ObservedEngine {
    fn Apply(&mut self, mutation: LoaderMutation) -> io::Result<Vec<LoaderEffect>> {
        let calls = &self.calls;
        match &mutation {
            LoaderMutation::InitializeLocalFrameDocument(_) => {
                let before = self.Query().DocumentOwners();
                let effects = self.inner.Apply(mutation)?;
                assert!(effects.is_empty());
                assert!(before.navigation.SentDidFinishLoad());
                assert!(Rc::ptr_eq(
                    &before.navigation,
                    &self.Query().DocumentOwners().navigation
                ));
                assert_eq!(calls.initialized.get(), 1);
                return Ok(effects);
            }
            LoaderMutation::Open { .. } => {
                calls.opens.set(calls.opens.get() + 1);
            }
            LoaderMutation::Fail { .. } => calls.failures.set(calls.failures.get() + 1),
            LoaderMutation::Stop => calls.stops.set(calls.stops.get() + 1),
            LoaderMutation::DocumentResourcesUpdated(_) => {
                calls.resource_replies.set(calls.resource_replies.get() + 1);
            }
            _ => {}
        }
        self.inner.Apply(mutation)
    }

    fn Update(
        &mut self,
        update: LoaderUpdate<'_>,
    ) -> io::Result<Vec<LoaderEffect>> {
        let calls = &self.calls;
        match &update {
            LoaderUpdate::Advance => {
                calls.advances.set(calls.advances.get() + 1);
                if calls.stop_during_update.replace(false) {
                    let frame = calls.frame.borrow().upgrade().unwrap();
                    assert!(Rc::ptr_eq(
                        &frame.GetDocumentLoader(),
                        &self.Query().DocumentOwners().navigation
                    ));
                    frame.StopAllLoaders();
                    assert_eq!(calls.stops.get(), 0);
                    return Ok(Vec::new());
                }
            }
            LoaderUpdate::ParseSuppliedDocument { .. } => {
                calls.supplied.set(calls.supplied.get() + 1)
            }
        }
        self.inner.Update(update)
    }

    fn Query(&self) -> &dyn FrameLoaderQueries {
        self.inner.Query()
    }

    fn BeginRenderingOpportunity(&mut self) -> LoaderResourceCompletionScope {
        self.inner.BeginRenderingOpportunity()
    }

    fn EndRenderingOpportunity(&mut self, scope: LoaderResourceCompletionScope) {
        self.inner.EndRenderingOpportunity(scope);
    }

    fn RunScriptTaskTurn(
        &mut self,
        milliseconds: f64,
        client: Option<&dyn ModuleTaskClient>,
    ) -> io::Result<bool> {
        self.inner.RunScriptTaskTurn(milliseconds, client)
    }
}
