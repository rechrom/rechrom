use loader_contracts::{
    LoaderCommitRequest, LoaderDocumentServices, LoaderDocumentWindowInstallation, LoaderResourceReport,
};
use navigation_history::{FrameLoadType, HistoryItemOwner, SessionHistoryState};
use std::{io, rc::Rc};

/// core/frame/local_frame_client.h: the frame's up-interface, owned by its
/// FrameLoader. The embedding implements it once (LocalFrameClientImpl,
/// core/exported/local_frame_client_impl.h); the main frame's instance wraps
/// the host's client, a child's wraps the child's binding. It also carries
/// the frame-owned steps of DocumentLoader::CommitNavigation
/// (document_loader.cc InitializeWindow / InstallNewDocument), which Blink
/// runs on the LocalFrame the client stands for.
// Kept: core/frame/local_frame_client.h, Blink's virtual LocalFrameClient
// (implemented by the embedding's LocalFrameClientImpl).
pub trait LocalFrameClient {
    /// document_loader.cc CommitNavigation → InitializeWindow /
    /// InstallNewDocument: retire the previous Document, install the
    /// Document this commit created (`commit.document`) and its new or reused
    /// Window. When unload ran, record its interval on
    /// `commit.owners.navigation` with `ApplyPreviousDocumentUnloadTiming`
    /// before publishing the new Window. Return that Window's executor.
    /// An initial synchronous empty navigation can keep an uninitialized
    /// WindowProxy lazy (local_window_proxy.cc:537-541).
    fn InstallNewDocument(
        &self,
        commit: &LoaderCommitRequest,
        synchronous_empty: bool,
    ) -> io::Result<Option<LoaderDocumentWindowInstallation>>;
    /// DocumentLoader::CommitNavigation's URL step
    /// (LocalFrameClient::DispatchDidCommitLoad) and InitializeWindow's
    /// navigation state: the committed HistoryItem and the Window's
    /// Navigation API.
    fn DidCommitNavigation(&self, commit: &LoaderCommitRequest);
    /// The committed Document's parser services (DocumentLoader::
    /// StartLoadingResponse hands the body to this Document's parser).
    fn PrepareDocumentServices(&self, url: &str) -> LoaderDocumentServices;
    /// Deliver resource completions within `allowance`.
    fn UpdateDocumentResources(
        &self,
        allowance: usize,
        drain_render_blocking: bool,
    ) -> io::Result<LoaderResourceReport>;
    /// LocalFrameView::ProcessUrlFragment after parsing the new Document.
    fn ProcessUrlFragment(&self, should_scroll: bool);
    /// LocalFrameClient::DispatchDidFinishLoad. A child's implementation
    /// takes the parent's load-event delay (`FrameLoader::
    /// TakeParentLoadEventDelay`) for the owner element's load event
    /// (HTMLFrameOwnerElement::DispatchLoad releases it after dispatch).
    fn DispatchDidFinishLoad(&self);
    /// LocalFrameClient::DispatchDidFailLoad.
    fn DispatchDidFailLoad(&self, message: &str);
    /// LocalFrameClient::DidUpdateCurrentHistoryItem (FrameLoader::
    /// SaveScrollState before a navigation replaces the current item).
    fn DidUpdateCurrentHistoryItem(&self);
    /// A same-document commit (History.pushState, a fragment, the Navigation
    /// API, a scriptless history traversal):
    /// LocalFrameClient::DidFinishSameDocumentNavigation.
    fn DidCommitSameDocumentNavigation(&self, item: &Rc<HistoryItemOwner>, load: FrameLoadType);
    /// LocalFrameClient::NavigateBackForward (History.go).
    fn NavigateBackForward(&self, delta: i32);
    /// LocalFrameClient::BackForwardLength / the browser's history offset
    /// (History.length, Navigation API entries).
    fn SessionHistoryState(&self) -> SessionHistoryState;
}
