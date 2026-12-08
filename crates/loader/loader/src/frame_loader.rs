//! FrameLoader's drive of one frame's DocumentLoader (core/loader/
//! frame_loader.cc, document_loader.cc), shared by the main frame and every
//! child frame. `LoaderEngine` decides when a commit, a resource delivery or
//! a load notification happens; the frame's `FrameLoaderClient` (Blink
//! LocalFrameClient and the frame-owned half of DocumentLoader::
//! CommitNavigation) does the frame-owned work it names. Every step here goes
//! through the engine's doors (`Apply` / `Update` / `Query`); the client only
//! answers.
//!
//! What differs between frames (IsMainFrame policy, the owner element, the
//! parent FetchContext, session history publication) stays in the
//! embedding's client implementations.
use crate::document_loader::{DocumentLoadBudget, DocumentLoaderNavigationState};
use crate::{
    LoaderCommitRequest, LoaderCommittedDocument, LoaderDocumentPipeline, LoaderDocumentServices,
    LoaderDocumentWindowInstallation, LoaderEffect, LoaderEngine, LoaderMutation,
    LoaderResourceReport, LoaderUpdate, ScriptHost,
};
use dom::frame_owner_loading::FrameOwnerNavigation;
use dom::persistent_document::PersistentDocument;
use loader_network::{RequestDestination, URLRequest};
use std::{io, rc::Rc};

/// The frame side of a `LoaderEngine` effect (Blink LocalFrameClient plus the
/// frame-owned steps of DocumentLoader::CommitNavigation). The embedding
/// implements it once for the main frame and once for child frames.
pub trait FrameLoaderClient {
    /// Lend the frame's `ScriptHost` for one `LoaderEngine::Update` call (a
    /// parser-blocking script runs mid-parse in it).
    fn WithScriptHost(&mut self, run: &mut dyn FnMut(&mut dyn ScriptHost));
    /// document_loader.cc CommitNavigation → InitializeWindow /
    /// InstallNewDocument: install the Document this commit creates (if it
    /// creates one) and its Window; returns the script executor the
    /// committed Window selected.
    fn InstallNewDocument(
        &mut self,
        request: &LoaderCommitRequest,
    ) -> io::Result<Option<LoaderDocumentWindowInstallation>>;
    /// DocumentLoader::CommitNavigation's URL publication
    /// (DispatchDidCommitLoad for the frame).
    fn CommitURL(&mut self, url: &str);
    /// DocumentLoader::InitializeWindow's navigation state: the committed
    /// HistoryItem and the Window's Navigation API.
    fn InitializeWindowNavigation(&mut self, loader: Rc<DocumentLoaderNavigationState>);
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

/// `LoaderEngine::Update` with the client's `ScriptHost` lent for the call.
pub fn UpdateWithClient<C: FrameLoaderClient + ?Sized>(
    engine: &mut LoaderEngine,
    client: &mut C,
    update: LoaderUpdate<'_>,
) -> io::Result<Vec<LoaderEffect>> {
    let mut update = Some(update);
    let mut result = None;
    client.WithScriptHost(&mut |host| {
        result = Some(engine.Update(host, update.take().expect("one Update per lent ScriptHost")));
    });
    result.expect("the frame client lends its ScriptHost")
}

/// document_loader.cc CommitNavigation, in its order for every frame:
/// InstallNewDocument, then (for a navigation commit) URL publication and
/// InitializeWindow's navigation state, then the parser services.
fn CommitNavigation<C: FrameLoaderClient + ?Sized>(
    client: &mut C,
    request: LoaderCommitRequest,
) -> io::Result<LoaderCommittedDocument> {
    let installation = client.InstallNewDocument(&request)?;
    if request.commit_url {
        client.CommitURL(&request.url);
        client.InitializeWindowNavigation(request.owners.navigation.clone());
    }
    let services = client.PrepareDocumentServices(&request.url);
    Ok(LoaderCommittedDocument {
        installation,
        services,
    })
}

/// Route one batch of `LoaderEngine` effects. A commit or resource request is
/// answered in the same task and the engine resumes, preserving Chromium's
/// single-task order; everything else is a notification.
pub fn RouteLoaderEffects<C: FrameLoaderClient + ?Sized>(
    engine: &mut LoaderEngine,
    client: &mut C,
    mut effects: Vec<LoaderEffect>,
) -> io::Result<()> {
    loop {
        let mut resume = false;
        for effect in effects {
            match effect {
                LoaderEffect::CommitNavigation(request) => {
                    let committed = CommitNavigation(client, request)?;
                    engine.Apply(LoaderMutation::DocumentCommitted(committed))?;
                    resume = true;
                }
                LoaderEffect::UpdateDocumentResources {
                    allowance,
                    drain_render_blocking_styles,
                } => {
                    let report =
                        client.UpdateDocumentResources(allowance, drain_render_blocking_styles)?;
                    engine.Apply(LoaderMutation::DocumentResourcesUpdated(report))?;
                    resume = true;
                }
                LoaderEffect::LoadFinished => client.DidFinishLoad(),
                _ => {}
            }
        }
        if !resume {
            return Ok(());
        }
        effects = UpdateWithClient(engine, client, LoaderUpdate::Advance)?;
    }
}

/// One loader step of a frame's task turn: advance the engine (body bytes,
/// parser, resources, load completion), route its effects, and report a
/// failure through the frame's client (DocumentLoader::LoadFailed →
/// LocalFrameClient::DispatchDidFailLoad).
pub fn AdvanceLoader<C: FrameLoaderClient + ?Sized>(
    engine: &mut LoaderEngine,
    client: &mut C,
) -> io::Result<()> {
    let result = match UpdateWithClient(engine, client, LoaderUpdate::Advance) {
        Ok(effects) => RouteLoaderEffects(engine, client, effects),
        Err(error) => Err(error),
    };
    if let Err(error) = &result {
        if let Some(message) = RecordLoadFailure(engine, error) {
            client.DidFailLoad(&message);
        }
    }
    result
}

/// Record a navigation failure on the engine; returns the message the
/// frame's client reports when the engine turns it into a load failure.
pub fn RecordLoadFailure(engine: &mut LoaderEngine, error: &io::Error) -> Option<String> {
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

/// One host task turn of a frame's loader: the turn's admission budget, the
/// navigation step, the loader-owned module script work (`pump` runs the
/// document pipeline's module steps in its realm) and the end of the turn.
pub fn RunLoaderTaskTurn<C: FrameLoaderClient + ?Sized>(
    engine: &mut LoaderEngine,
    client: &mut C,
    milliseconds: f64,
    pump: impl FnOnce(&mut dyn LoaderDocumentPipeline, usize) -> io::Result<usize>,
) -> io::Result<()> {
    engine
        .Apply(LoaderMutation::BeginTaskTurn { milliseconds })
        .expect("loader input cannot fail");
    AdvanceLoader(engine, client)?;
    engine.RunScriptTaskTurn(milliseconds, pump)?;
    engine
        .Apply(LoaderMutation::EndTaskTurn)
        .expect("loader input cannot fail");
    Ok(())
}

/// FrameLoader::DetachDocumentLoader before the frame's next navigation
/// reuses its loader (keeping the previous history item), then the frame's
/// current Document bound as the one the commit replaces.
pub fn PrepareForNavigation(
    engine: &mut LoaderEngine,
    current: Rc<std::cell::RefCell<dom::DOM>>,
) -> io::Result<()> {
    engine
        .Apply(LoaderMutation::PrepareForDocumentNavigation)
        .expect("loader input cannot fail");
    engine.Apply(LoaderMutation::BindDocument(current)).map(|_| ())
}

/// An embedding-supplied body for the frame's bound Document
/// (DocumentLoader::CommitData over a body the frame already has): request
/// the commit for the current URL, then parse `source` to completion in one
/// blocking turn.
pub fn ParseSuppliedDocument<C: FrameLoaderClient + ?Sized>(
    engine: &mut LoaderEngine,
    client: &mut C,
    source: &str,
    chunk_size: usize,
    token_budget: usize,
) -> io::Result<()> {
    let effects = engine.Apply(LoaderMutation::PrepareSuppliedDocument)?;
    RouteLoaderEffects(engine, client, effects)?;
    UpdateWithClient(
        engine,
        client,
        LoaderUpdate::ParseSuppliedDocument {
            source,
            chunk_size,
            token_budget,
        },
    )
    .map(|_| ())
}

/// FrameLoader::StartNavigation's request for a frame-owner child navigation:
/// the owner's resource request as a document request.
pub fn ChildFrameDocumentRequest(navigation: &FrameOwnerNavigation) -> URLRequest {
    URLRequest {
        url: navigation.request.url.AsStr().to_owned(),
        method: navigation.request.method.clone(),
        referrer: navigation.request.referrer.clone(),
        headers: navigation.request.headers.clone(),
        body: navigation.request.body.clone(),
        encoded_body: navigation.request.encoded_body.clone(),
        navigation: navigation.request.navigation.clone(),
        destination: RequestDestination::kDocument,
        ..Default::default()
    }
}

/// The body of an about: child navigation: an `about:srcdoc` commit parses
/// the owner element's srcdoc attribute (FrameLoader::CommitNavigation →
/// DocumentLoader's srcdoc data, html_frame_owner_element srcdoc), every
/// other about: URL an empty Document.
pub fn AboutDocumentSource(
    url: &str,
    parent: &PersistentDocument,
    owner: dom::Node,
) -> io::Result<String> {
    if url != "about:srcdoc" {
        return Ok(String::new());
    }
    let node = parent
        .FindNodeById(owner.Id())
        .ok_or_else(|| io::Error::other("removed frame owner"))?;
    Ok(parent
        .Node(node)
        .FindAttribute("srcdoc")
        .map_or_else(String::new, |attribute| attribute.value.clone()))
}

/// Start a child frame's navigation (FrameLoader::StartNavigation →
/// DocumentLoader::StartLoading). An about: URL commits synchronously with a
/// supplied body (`about_source` reads it: the owner's srcdoc or empty) and
/// finishes its load in this task; any other URL starts the network load,
/// which later task turns advance.
pub fn StartChildFrameNavigation<C: FrameLoaderClient + ?Sized>(
    engine: &mut LoaderEngine,
    client: &mut C,
    navigation: &FrameOwnerNavigation,
    about_source: impl FnOnce(&str) -> io::Result<String>,
) -> io::Result<()> {
    let request = ChildFrameDocumentRequest(navigation);
    let url = request.url.clone();
    if !url.starts_with("about:") {
        engine.Apply(LoaderMutation::Open {
            request,
            budget: DocumentLoadBudget::default(),
        })?;
        return Ok(());
    }
    let source = about_source(&url)?;
    engine.Apply(LoaderMutation::AdmitSuppliedDocumentRequest(request))?;
    let committed = engine.Apply(LoaderMutation::CommitURL(url))?;
    RouteLoaderEffects(engine, client, committed)?;
    UpdateWithClient(
        engine,
        client,
        LoaderUpdate::ParseSuppliedDocument {
            source: &source,
            chunk_size: 4096,
            token_budget: 4096,
        },
    )?;
    UpdateWithClient(engine, client, LoaderUpdate::FinishSuppliedStyleSheets)?;
    let finished = UpdateWithClient(engine, client, LoaderUpdate::FinishSuppliedLoad)?;
    RouteLoaderEffects(engine, client, finished)
}
