//! Commands, effects, read views and services shared between a frame
//! and its selected loading engine. The frame retains the original aliases
//! while the engine is borrowed for parser or script execution.
#![allow(non_snake_case)]

mod assembly;
mod navigation;
pub use assembly::{FrameLoaderQueries, ILoaderEngine};
pub use navigation::{ChildFrameOwner, LoaderCommitReason, LoaderDocumentOwners, NavigationDocument};
pub use resources::{ImageDownloadId, ImageDownloadResult};

use dom::DOM;
use document_state::{DocumentLoadBudget, DocumentLoadProgress, DocumentLoaderStatus, DocumentParserDriver};
use resources::IResourceFetchEngine;
use url_loader::{URLRequest, URLWakeCallback};
use std::{cell::{Cell, RefCell}, io, rc::Rc};

/// Stable services supplied by the embedding document. The Loader keeps the
/// document owner (the parser builds into it, load completion reads it) and
/// consumes `parser` exactly once to create its pipeline.
pub struct LoaderDocumentServices {
    pub document: Rc<RefCell<DOM>>,
    /// The host's per-document parser services (resource clients, script
    /// bindings, the render-blocking media evaluator). Opaque to the Loader.
    pub parser: ParserServices,
}

/// The embedding installed a replacement Document/Window. Its scheduler must
/// retain the executor selected by that same Window transition.
pub struct LoaderDocumentWindowInstallation {
    pub script_executor: Option<ScriptExecutor>,
}

/// The script executor the committed Window selected (opaque to the Loader).
pub trait LoaderScriptExecutor {
    /// A reused global can leave an old Window record alive after replacement.
    fn IsCurrent(&self) -> bool;
    /// Route module compilation completions to the navigation's wake
    /// callback (the executor outlives any one pipeline).
    fn SetModuleCompilationWake(&self, wake: Option<URLWakeCallback>);
}
/// The frame retains its Window. Neither the Loader nor the script pipeline
/// may extend its lifetime through this connection.
pub type ScriptExecutor = std::rc::Weak<dyn LoaderScriptExecutor>;

/// Per-document services assemble the pipeline for their own Window, or
/// a scriptless parser. No concrete service, Window or scheduler crosses.
pub trait LoaderParserServices {
    fn ScriptExecutor(&self) -> Option<ScriptExecutor>;
    fn CreateDocumentPipeline(
        self: Box<Self>,
        document: Rc<RefCell<DOM>>,
        resources: Rc<dyn IResourceFetchEngine>,
        url: &str,
    ) -> io::Result<Box<dyn LoaderDocumentPipeline>>;
}
pub type ParserServices = Box<dyn LoaderParserServices>;

impl LoaderDocumentServices {
    // InitializeWindow precedes InstallNewDocument (document_loader.cc:
    // 3044–3045, 3179–3192). Two script-enabled Windows can still differ.
    pub fn ValidateWindow(&self, installed: Option<&ScriptExecutor>) -> io::Result<()> {
        match (installed, self.parser.ScriptExecutor()) {
            (None, None) => Ok(()),
            (Some(window), Some(parser))
                if window.ptr_eq(&parser) && window.upgrade().is_some_and(|w| w.IsCurrent()) =>
            {
                Ok(())
            }
            _ => Err(io::Error::other(
                "parser services must belong to the installed Window",
            )),
        }
    }
}

/// The main Window's task queue around a module step. The loader owns
/// admission and the pipeline owns its executor (script_runner.cc:206–272,
/// module_script_loader.cc:290–401). Child turns run the step directly.
pub trait ModuleTaskClient {
    fn FlushTasks(&self);
    fn PerformMicrotaskCheckpoint(&self);
}

/// The parsing pipeline for one opened document: HTMLDocumentParser's host
/// side (html_parser_script_runner.cc, core/script/script_runner.cc and the
/// parser's resource discovery). The parser services create it per
/// committed document; LoaderEngine retains it and drives it.
///
/// A script-disabled document has a pipeline without a script schedule: its
/// task budget is always available, it has no dynamic scripts and dispatches
/// no script-visible load event.
pub trait LoaderDocumentPipeline: ScriptHost {
    /// True when this pipeline runs the document's script schedule.
    fn RunsScripts(&self) -> bool;
    /// DocumentLoader::CommitData → HTMLDocumentParser creation.
    fn BeginDocument(&mut self, loader: &mut dyn DocumentParserDriver) -> io::Result<()>;
    fn BeginTaskTurn(&mut self, nonblocking: bool);
    fn HasTaskBudget(&self) -> bool;
    fn ConsumeTaskBudget(&mut self);
    /// Advance up to `limit` module steps in the committed Window's realm.
    fn PumpModuleScripts(&mut self, limit: usize) -> io::Result<usize>;
    fn HasPendingDynamicScripts(&self) -> bool;
    fn StopModuleLoading(&self);
    fn HasPendingRenderBlockingStyleSheets(&self) -> bool;
    fn DidBeginRendering(&self);
}

/// Synchronous part of the installed pipeline. The script side borrows
/// its client for one call. A parser-blocking script still runs mid-pump
/// (html_parser_script_runner.cc), before the parser sees later tokens.
pub trait ScriptHost {
    /// HTMLDocumentParser::PumpTokenizer, running parser-blocking scripts.
    fn PumpDocument(
        &mut self,
        loader: &mut dyn DocumentParserDriver,
        budget: DocumentLoadBudget,
    ) -> io::Result<DocumentLoadProgress>;
    /// After the parser finished: deferred scripts, DOMContentLoaded and the
    /// remaining parser-inserted sheets. True once parsing is complete.
    fn PollDocumentCompletion(&mut self) -> io::Result<bool>;
    /// Parse an embedding-supplied body to completion in one blocking turn.
    fn ParseSuppliedDocument(
        &mut self,
        loader: &mut dyn DocumentParserDriver,
        source: &str,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<()>;
    /// Script-visible part of Document::ImplicitClose / LocalDOMWindow load:
    /// readystatechange and load dispatch for a script-enabled document.
    fn DispatchLoadEvent(&mut self);
}

/// The host's half of a document commit (document_loader.cc CommitNavigation
/// → InstallNewDocument). The Loader names what must happen; the host owns the
/// Page/Frame state that changes with the Document.
#[derive(Clone)]
pub struct LoaderCommitRequest {
    pub url: String,
    /// Create and install a new Document/Window (InitializeWindow and
    /// InstallNewDocument). False when the host already prepared it.
    pub initialize_document: bool,
    /// Select ordinary navigation, a supplied body or a static replacement.
    pub reason: LoaderCommitReason,
    pub resources: Rc<dyn IResourceFetchEngine>,
    pub owners: LoaderDocumentOwners,
    /// The Document the Loader created for this commit, with its Window
    /// decision. Present when `initialize_document` is set and the host bound
    /// its current Document (`LoaderMutation::BindDocument`).
    pub document: Option<Rc<NavigationDocument>>,
}

impl std::fmt::Debug for LoaderCommitRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoaderCommitRequest")
            .field("url", &self.url)
            .field("initialize_document", &self.initialize_document)
            .field("replacement", &self.reason.IsReplacement())
            .finish_non_exhaustive()
    }
}

impl PartialEq for LoaderCommitRequest {
    fn eq(&self, other: &Self) -> bool {
        self.url == other.url
            && self.initialize_document == other.initialize_document
            && std::mem::discriminant(&self.reason) == std::mem::discriminant(&other.reason)
            && Rc::ptr_eq(&self.resources, &other.resources)
            && Rc::ptr_eq(&self.owners.navigation, &other.owners.navigation)
            && match (&self.document, &other.document) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}
impl Eq for LoaderCommitRequest {}

/// The host's reply to `LoaderEffect::CommitNavigation`.
pub struct LoaderCommittedDocument {
    /// Present when the host installed a new Window; it selects the script
    /// executor the parser schedules against.
    pub installation: Option<LoaderDocumentWindowInstallation>,
    pub services: LoaderDocumentServices,
}

/// The host's reply to `LoaderEffect::UpdateDocumentResources`: how many
/// completions it delivered and the load-blocking facts it owns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoaderResourceReport {
    pub completed: usize,
    pub pending_image_events: bool,
    pub pending_load_blocking_images: bool,
}

pub enum LoaderMutation {
    /// WebContents::DownloadImage -> ImageDownloaderImpl::DownloadImage
    /// (modules/image_downloader/image_downloader_impl.cc:181-230).
    DownloadImage { request: URLRequest, preferred_size: u32 },
    /// TabIcon::SetData (tab_icon.cc:157-181) supplies a decoded image
    /// to the UI. Register it in the receiving document's resource namespace.
    RegisterEmbeddedImage,
    /// FrameLoader::StartNavigation → DocumentLoader::StartLoading.
    Open {
        request: URLRequest,
        budget: DocumentLoadBudget,
    },
    /// An about: navigation has a resident response and no URLLoader.
    OpenAbout { request: URLRequest, source: String },
    /// ScriptController::ExecuteJavaScriptURL, script_controller.cc:270–301.
    /// The Window has checked CSP and obtained a primitive string result.
    CommitJavaScriptURL {
        source: dom::Node,
        result: Rc<[u16]>,
        credentialless: bool,
    },
    /// Reply to `LoaderEffect::CommitNavigation`.
    DocumentCommitted(LoaderCommittedDocument),
    /// Reply to `LoaderEffect::UpdateDocumentResources`.
    DocumentResourcesUpdated(LoaderResourceReport),
    /// The frame's current Document owner. The Loader creates the next
    /// Document from it at commit (blob registry, Window reuse).
    BindDocument(Rc<RefCell<DOM>>),
    /// FrameLoader::Init (frame_loader.cc:251-306), before a child is
    /// installed. No script, network request or load notification.
    InitializeLocalFrameDocument(Rc<dom::document_policy::DocumentPolicyFeatureState>),
    /// A child frame's owner facts (FrameLoader's `frame_->Owner()` and
    /// parent Document): the Loader creates the child's next Document from
    /// the parent and the owner policy at commit
    /// (DocumentLoader::InitializeWindow, SecurityContextInit for a child).
    BindFrameOwner(ChildFrameOwner),
    /// FrameLoader::StopAllLoaders.
    Stop,
    /// DocumentLoader::LoadFailed.
    Fail {
        kind: io::ErrorKind,
        message: String,
    },
    /// The container policy the frame owner requires
    /// (DocumentLoader::CalculateRequiredDocumentPolicy), applied before the
    /// response commit.
    BindRequiredDocumentPolicy(Rc<dom::document_policy::DocumentPolicyFeatureState>),
    /// Diagnostic read-ahead of the body (Rechrom tracing only).
    EnableDiagnosticReadAhead { scripting: bool },
    /// The task-runner wake the URL loaders and module compilation post to.
    SetWakeCallback(URLWakeCallback),
    /// FrameLoader::DetachDocumentLoader before a new navigation reuses the
    /// frame (keeps the previous history item).
    PrepareForDocumentNavigation,
    /// A document the embedding built without the network loader starts parsing.
    AdoptDocument,
    /// An embedding-supplied body: request the commit for the current URL.
    PrepareSuppliedDocument,
    /// A host task turn begins (`milliseconds` is its budget; 0 = one step).
    BeginTaskTurn { milliseconds: f64 },
    EndTaskTurn,
    /// Document::BeginLifecycleUpdatesIfRenderingReady: the first rendering
    /// opportunity was taken.
    DidBeginRendering,
}

/// The host-driven lifecycle steps: each may run script (a parser-blocking
/// `<script>` runs mid-parse), using the installed pipeline's `ScriptHost`.
pub enum LoaderUpdate<'a> {
    /// One bounded navigation turn: body, parser, resources, completion.
    Advance,
    /// Parse an embedding-supplied body to completion in one blocking turn.
    ParseSuppliedDocument { source: &'a str, chunk_size: usize, token_budget: usize },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoaderEffect {
    /// Opaque client identity. Only Query exposes the completed bitmap.
    ImageDownloadStarted(ImageDownloadId),
    EmbeddedImageRegistered(u64),
    LoadingStarted,
    /// The host must commit the document, then reply with
    /// `LoaderMutation::DocumentCommitted` and call `Advance` again.
    CommitNavigation(LoaderCommitRequest),
    DocumentInstalled,
    DocumentBound,
    DocumentStarted,
    /// Document::FinishedParsing, after DOMContentLoaded and before CheckCompleted.
    FinishedParsing,
    /// The host must deliver resource completions within `allowance`, then
    /// reply with `LoaderMutation::DocumentResourcesUpdated` and call
    /// `Advance` again.
    UpdateDocumentResources {
        allowance: usize,
        drain_render_blocking_styles: bool,
    },
    AwaitingCompletion,
    LoadFinished,
    Stopped,
    LoadFailed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoaderStatus {
    Idle,
    Loading,
    Parsing,
    WaitingForCompletion,
    Finished,
    Stopped,
    Failed(String),
}

/// The original open/load lifecycle state. Synchronous document consumers
/// retain an alias to this owner; they never infer completion from network IO.
#[derive(Default)]
pub struct LoaderDocumentLifecycleState {
    loading: Cell<bool>,
}
impl LoaderDocumentLifecycleState {
    pub fn IsLoading(&self) -> bool {
        self.loading.get()
    }
}

/// The engine keeps the sole writer. Old frame and Window aliases can
/// observe completion but cannot change the state of a new navigation.
#[derive(Default)]
pub struct LoaderDocumentLifecycle(Rc<LoaderDocumentLifecycleState>);

impl LoaderDocumentLifecycle {
    pub fn State(&self) -> Rc<LoaderDocumentLifecycleState> {
        self.0.clone()
    }
    pub fn SetIsLoading(&mut self, loading: bool) {
        self.0.loading.set(loading);
    }
    pub fn IsLoading(&self) -> bool {
        self.0.IsLoading()
    }
}

/// Opaque saved admission state while a rendering opportunity runs. Rendering
/// may resolve styles, but it must not admit unrelated network completions.
pub struct LoaderResourceCompletionScope(Option<usize>);

impl LoaderResourceCompletionScope {
    pub fn suspend(allowance: &mut Option<usize>) -> Self {
        Self(allowance.replace(0))
    }

    pub fn restore(self, allowance: &mut Option<usize>) {
        *allowance = self.0;
    }
}
