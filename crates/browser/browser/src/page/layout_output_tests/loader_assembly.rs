//! Exercise the public loader assembly while retaining the real frame client,
//! navigation state, parser and resource delivery.
mod document;
mod fetch;
mod frame;
mod pipeline;
use super::*;
use loader::{
    FrameLoaderQueries, IFrameLoaderEngine, ILoaderEngine, LoaderEffect,
    LoaderMutation, LoaderResourceCompletionScope, LoaderUpdate, ModuleTaskClient,
};
use std::rc::Weak;

#[derive(Default)]
pub(super) struct ObservedLoader {
    pub bitmap: RefCell<Weak<RefCell<ObservedBitmap>>>,
    pub bitmap_queries: Rc<Cell<usize>>,
    pub frames: RefCell<Vec<Rc<Calls>>>,
    pub fetches: Rc<fetch::Fetches>,
}

#[derive(Default)]
pub(super) struct Calls {
    pub admissions: Cell<usize>,
    pub frame_inits: Cell<usize>,
    pub commits: Cell<usize>,
    pub script_turns: Cell<usize>,
    pub initialized: Cell<usize>,
    pub starts: Cell<usize>,
    pub replacements: Cell<usize>,
    pub pumps: Cell<usize>,
    pub parsers: RefCell<Vec<dom::Node>>,
    pub reject_parser: Cell<bool>,
    pub selections: RefCell<Vec<String>>,
    pub reject_selection: Cell<bool>,
    pub pipelines: Cell<usize>,
    pub pipeline_drops: Cell<usize>,
    pub pumped: RefCell<Vec<usize>>,
    pub reject_pipeline: Cell<bool>,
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
    frame: RefCell<Weak<frame::Frame>>,
}

impl Calls {
    pub(super) fn owns_frame(&self, installed: &Rc<dyn IFrameLoaderEngine>) -> bool {
        let frame: Rc<dyn IFrameLoaderEngine> = self.frame.borrow().upgrade().unwrap();
        Rc::ptr_eq(&frame, installed)
    }
}

pub(super) struct ObservedBitmap(Rc<Cell<usize>>);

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

impl ObservedLoader {
    /// Exercise the real Page base with three independently selected children.
    pub(super) fn install(self: &Rc<Self>) -> Box<dyn PageLoader> {
        use crate::DecodeServices;
        let bitmap = Rc::new(RefCell::new(ObservedBitmap(self.bitmap_queries.clone())));
        *self.bitmap.borrow_mut() = Rc::downgrade(&bitmap);
        Box::new(BrowserLoader::new(
            Box::new(ObservedFrames(self.clone())),
            fetch::observe(self.fetches.clone()),
            crate::page_decode_engine(DecodeServices {
                bitmap_decoder: Some(bitmap),
                ..Default::default()
            }),
            None,
        ))
    }
}

/// Observe the leaf underneath the production Page, frame and document engines.
pub(super) fn with_parser(calls: Rc<Calls>) -> Box<dyn PageLoader> {
    Box::new(BrowserLoader::new(
        Box::new(loader::FrameAttachmentEngine::new(Rc::new(
            document::ObservedSelection::new(calls),
        ))),
        crate::page_resource_fetch_engine(),
        crate::page_decode_engine(Default::default()),
        None,
    ))
}

struct ObservedFrames(Rc<ObservedLoader>);

impl loader::IFrameAttachmentEngine for ObservedFrames {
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
                Rc::new(document::ObservedSelection::new(calls.clone())),
            ),
            calls: calls.clone(),
        };
        let engine = ObservedEngine {
            inner: crate::loader_engine_with_document(Box::new(document)),
            calls: calls.clone(),
        };
        let frame = Rc::new(frame::Frame {
            inner: crate::FrameLoaderEngine::new(Box::new(engine), owner, client),
            calls: calls.clone(),
        });
        *calls.frame.borrow_mut() = Rc::downgrade(&frame);
        self.0.frames.borrow_mut().push(calls);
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
        if let LoaderMutation::DocumentCommitted(mut commit) = mutation {
            commit.services.parser = Box::new(pipeline::Services {
                inner: commit.services.parser,
                resources: self.Query().Resources(),
                calls: calls.clone(),
            });
            return self.inner.Apply(LoaderMutation::DocumentCommitted(commit));
        }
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
