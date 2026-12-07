//! FrameLoader / DocumentLoader hosting shared by the main frame and every
//! child frame. Each frame's `LoaderEngine` decides when a commit, a resource
//! delivery or a load notification happens; the frame's `LoaderHost` does the
//! frame-owned work it names. The steps every frame takes in the same order
//! (DocumentLoader::CommitNavigation, a loader task turn's Advance and its
//! failure report, the parser services over the frame's FrameDocument) live
//! here once. What differs between frames is LocalFrameClient / FrameLoader
//! IsMainFrame policy and stays in the two hosts: `PageLoaderHost`
//! (opening.rs: browser-driven navigation through PageClient, session
//! history, the Page's Window and interaction owners) and `FrameLoaderHost`
//! (local_frame_navigation.rs: owner element, parent FetchContext, the
//! owner's load event).
use super::*;
use loader::{
    LoaderCommitRequest, LoaderCommittedDocument, LoaderDocumentServices,
    LoaderDocumentWindowInstallation, LoaderMutation, LoaderResourceReport,
};
use script_runner::{LoaderScriptServices, ParserServices, ScriptLoadingHost};

/// The host side of a `LoaderEngine` effect. Implemented by `PageLoaderHost`
/// (main frame) and `FrameLoaderHost` (subframes).
pub(super) trait LoaderHost: ScriptLoadingHost {
    /// document_loader.cc CommitNavigation → InitializeWindow /
    /// InstallNewDocument: install the Document this commit creates (if it
    /// creates one) and its Window; returns the script executor the
    /// committed Window selected, for the Loader.
    fn InstallNewDocument(
        &mut self,
        request: &LoaderCommitRequest,
    ) -> io::Result<Option<LoaderDocumentWindowInstallation>>;
    /// DocumentLoader::CommitNavigation's URL publication
    /// (DispatchDidCommitLoad for the frame).
    fn CommitURL(&mut self, url: &str);
    /// DocumentLoader::InitializeWindow's navigation state: the committed
    /// HistoryItem and the Window's Navigation API.
    fn InitializeWindowNavigation(
        &mut self,
        loader: Rc<loader::document_loader::DocumentLoaderNavigationState>,
    );
    /// The committed Document's parser services (DocumentLoader::
    /// StartLoadingResponse hands the body to this Document's parser).
    fn PrepareDocumentServices(&mut self, document_url: &str) -> LoaderDocumentServices;
    /// Deliver resource completions within `allowance`.
    fn UpdateDocumentResources(
        &mut self,
        allowance: usize,
        drain_render_blocking_styles: bool,
    ) -> io::Result<LoaderResourceReport>;
    /// LocalFrameClient::DispatchDidFinishLoad.
    fn DidFinishLoad(&mut self);
    /// LocalFrameClient::DispatchDidFailLoad.
    fn DidFailLoad(&mut self, message: &str);
}

/// document_loader.cc CommitNavigation, in its order for every frame:
/// InstallNewDocument, then (for a navigation commit) URL publication and
/// InitializeWindow's navigation state, then the parser services.
fn CommitNavigation<H: LoaderHost>(
    host: &mut H,
    request: LoaderCommitRequest,
) -> io::Result<LoaderCommittedDocument> {
    let installation = host.InstallNewDocument(&request)?;
    if request.commit_url {
        host.CommitURL(&request.url);
        host.InitializeWindowNavigation(request.owners.navigation.clone());
    }
    let services = host.PrepareDocumentServices(&request.url);
    Ok(LoaderCommittedDocument {
        installation,
        services,
    })
}

/// Route one batch of `LoaderEngine` effects. A commit or resource request is
/// answered in the same task and the engine resumes, preserving Chromium's
/// single-task order; everything else is a notification.
pub(super) fn RouteLoaderEffects<H: LoaderHost>(
    engine: &mut LoaderEngine,
    host: &mut H,
    mut effects: Vec<LoaderEffect>,
) -> io::Result<()> {
    loop {
        let mut resume = false;
        for effect in effects {
            match effect {
                LoaderEffect::CommitNavigation(request) => {
                    let committed = CommitNavigation(host, request)?;
                    engine.Apply(LoaderMutation::DocumentCommitted(committed))?;
                    resume = true;
                }
                LoaderEffect::UpdateDocumentResources {
                    allowance,
                    drain_render_blocking_styles,
                } => {
                    let report =
                        host.UpdateDocumentResources(allowance, drain_render_blocking_styles)?;
                    engine.Apply(LoaderMutation::DocumentResourcesUpdated(report))?;
                    resume = true;
                }
                LoaderEffect::LoadFinished => host.DidFinishLoad(),
                _ => {}
            }
        }
        if !resume {
            return Ok(());
        }
        effects = engine.Update(&mut LoaderScriptHost(&mut *host), loader::LoaderUpdate::Advance)?;
    }
}

/// One loader step of a frame's task turn: advance the engine (body bytes,
/// parser, resources, load completion), route its effects, and report a
/// failure through the frame's client (DocumentLoader::LoadFailed →
/// LocalFrameClient::DispatchDidFailLoad).
pub(super) fn AdvanceLoader<H: LoaderHost>(
    engine: &mut LoaderEngine,
    host: &mut H,
) -> io::Result<()> {
    let result = match engine.Update(&mut LoaderScriptHost(&mut *host), loader::LoaderUpdate::Advance) {
        Ok(effects) => RouteLoaderEffects(engine, host, effects),
        Err(error) => Err(error),
    };
    if let Err(error) = &result {
        if let Some(message) = RecordLoadFailure(engine, error) {
            host.DidFailLoad(&message);
        }
    }
    result
}

/// Record a navigation failure on the engine; returns the message the
/// frame's client reports when the engine turns it into a load failure.
pub(super) fn RecordLoadFailure(engine: &mut LoaderEngine, error: &io::Error) -> Option<String> {
    match engine
        .Apply(LoaderMutation::Fail {
            kind: error.kind(),
            message: error.to_string(),
        })
        .expect("recording a navigation failure cannot fail")
        .pop()
    {
        Some(LoaderEffect::LoadFailed(message)) => Some(message),
        _ => None,
    }
}

/// The committed Document's parser services, for any frame: its
/// ResourceFetcher, its Window's script services (none without scripting),
/// and HTMLLinkElement's render-blocking media evaluation over the frame's
/// ConstraintSpace with the Page's color-scheme and forced-colors state (the
/// same evaluator style resolution uses).
pub(super) fn FrameDocumentServices(
    document: Rc<RefCell<DOM>>,
    resources: Rc<DocumentResourceFetcher>,
    scripts: Option<LoaderScriptServices>,
    page: Weak<PageState>,
    constraints: Rc<RefCell<ConstraintSpace>>,
) -> LoaderDocumentServices {
    LoaderDocumentServices {
        document,
        parser: Box::new(ParserServices {
            resources,
            scripts,
            render_blocking_media_matches: Rc::new(move |condition| {
                let Some(page) = page.upgrade() else {
                    return false;
                };
                let constraints = constraints.borrow();
                let values = crate::page::lifecycle::style_step::MediaValuesForLayout(
                    &constraints,
                    page.preferred_color_scheme.get(),
                    page.forced_colors.get(),
                );
                let evaluator =
                    style::parsed_style_sheet::CachedMediaQueryEvaluator::FromCachedData(&values);
                let queries = style::parser::media_query_parser::ParseMediaQuerySet(condition);
                evaluator.EvalSet(&queries)
            }),
        }),
    }
}

impl FrameDocument {
    /// DocumentLoader::CommitNavigation's document step for any frame: the
    /// Document takes its committed navigation token and its
    /// ResourceFetcher (FrameFetchContext) the committed URL.
    pub(super) fn CommitNavigationDocumentURL(&self, url: &str) {
        self.document
            .borrow()
            .GetDocument()
            .CommitNavigationDocumentToken();
        if let Some(resources) = self.Resources() {
            resources.SetDocumentURL(url.to_owned());
        }
    }
}
