//! LocalFrameClientImpl (core/exported/local_frame_client_impl.cc): every
//! LocalFrame's one `loader::LocalFrameClient`, owned by the frame's
//! FrameLoader. Its embedder binding is the frame's
//! `WebLocalFrameClient`: the host's for the main frame, a
//! `SubframeWebClient` for a child frame (Rechrom's in-renderer stand-in for
//! the browser process's subframe NavigationRequest and
//! NavigationControllerImpl). What differs between the main frame and an
//! iframe is that binding and the frame's owner element, never a code path.
//!
//! Also here: the frame-owned steps of DocumentLoader::CommitNavigation
//! (document_loader.cc InitializeWindow / InstallNewDocument) the client
//! runs on its LocalFrame, the frame's script load client, FrameLoader::
//! StartNavigation's frame side (target resolution, form submission tasks,
//! owner navigations) and the frame tree's loader task turn.
use ::dom::IDocumentToken as _;
use super::local_frame::LocalFrame;
use super::*;
use dom::frame_owner_loading::FrameOwnerNavigation;
use loader::{LoaderCommitRequest, LoaderDocumentServices, LoaderResourceReport};
use navigation_history::{FrameLoadType, HistoryItemOwner, SessionHistoryState};
use script_runner::{ParserClient, ParserServices};

/// core/exported/local_frame_client_impl.h.
pub(crate) struct LocalFrameClientImpl {
    pub(super) frame: Weak<LocalFrame>,
    /// The frame's WebLocalFrameClient binding (WebLocalFrameImpl::Client).
    pub(super) web_client: Rc<RefCell<dyn WebLocalFrameClient>>,
    /// The Window InstallNewDocument created (or reused) for the commit in
    /// progress, whose FrameLoader::DispatchDidClearDocumentOfWindowObject
    /// runs once the commit published the Document's URL and origin
    /// (`PrepareDocumentServices`), before the parser starts.
    pending_did_clear_window: RefCell<Option<Weak<script_runner::local_dom_window::LocalDOMWindow>>>,
}

#[allow(non_snake_case)]
impl LocalFrameClientImpl {
    pub(super) fn new(frame: &Rc<LocalFrame>, web_client: Rc<RefCell<dyn WebLocalFrameClient>>) -> Self {
        Self {
            frame: Rc::downgrade(frame),
            web_client,
            pending_did_clear_window: RefCell::new(None),
        }
    }
    /// The frame's WebLocalFrameClient (the host's for the main frame; a
    /// child frame's SubframeWebClient forwards to it).
    pub(crate) fn WebClient(&self) -> Rc<RefCell<dyn WebLocalFrameClient>> {
        self.web_client.clone()
    }
    fn Frame(&self) -> Option<Rc<LocalFrame>> {
        self.frame.upgrade()
    }
    /// LocalFrameClientImpl::BeginNavigation for the frame's own navigation
    /// (FrameLoader::StartNavigation). A frame with an owner element runs it
    /// in this renderer: the browser's subframe NavigationRequest commits
    /// back into the same frame's FrameLoader (RenderFrameImpl::
    /// BeginNavigation -> CommitNavigation). The outermost frame's request
    /// is the host's (RequestContextFrameType::kTopLevel): it comes back
    /// through Page::OpenRequest -> FrameLoader::CommitNavigation.
    pub(crate) fn BeginNavigation(&self, request: NavigationRequest, load_type: FrameLoadType) {
        let Some(frame) = self.Frame() else {
            return;
        };
        if frame.state.Owner().is_none() {
            self.web_client.borrow_mut().DidRequestNavigation(&request);
            return;
        }
        frame.StartFrameOwnerNavigation(request.request, load_type);
    }
}

impl loader::LocalFrameClient for LocalFrameClientImpl {
    fn InstallNewDocument(
        &self,
        commit: &LoaderCommitRequest,
        synchronous_empty: bool,
    ) -> io::Result<Option<loader::LoaderDocumentWindowInstallation>> {
        if !commit.initialize_document {
            return Ok(None);
        }
        let frame = self
            .Frame()
            .ok_or_else(|| io::Error::other("detached LocalFrame commit"))?;
        let installation = frame.CommitNewDocument(commit, synchronous_empty)?;
        *self.pending_did_clear_window.borrow_mut() =
            frame.DomWindow().map(|window| Rc::downgrade(&window));
        Ok(installation)
    }

    fn DidCommitNavigation(&self, commit: &LoaderCommitRequest) {
        let url = commit.url.as_str();
        let loader = &commit.owners.navigation;
        let Some(frame) = self.Frame() else {
            return;
        };
        let Some(runtime) = frame.CurrentDocument() else {
            return;
        };
        // DocumentLoader::CommitNavigation's URL step: the Document's
        // committed token and URL, its fetch context's URL and the Window's
        // location (the Document's origin was selected at its creation and
        // stays).
        // CreateWebNavigationParamsToCloneDocument keeps the previous
        // DocumentToken and URL. Its policy snapshot already installed both.
        if !commit.reason.IsReplacement() {
            runtime.CommitNavigationDocumentURL(url);
            runtime.document.Apply(document::DocumentInput::CommitUrl(url));
        }
        let window = runtime.Window();
        if let Some(window) = &window {
            window.SetURL(url.to_owned());
            // The Window's Performance reads its Document's DocumentLoader
            // (PerformanceNavigation::type / redirectCount,
            // performance_navigation.cc:45-71; WindowPerformance::
            // CreateNavigationTimingInstance, window_performance.cc:
            // 461-480): the committed navigation's facts. The redirect count
            // is the DocumentLoadTiming's, 0 after a cross-origin redirect
            // (PerformanceNavigation::redirectCount; PerformanceNavigation-
            // Timing::redirectCount without Timing-Allow-Origin exposure,
            // performance_navigation_timing.cc:75-88,236-242).
            let timing = loader.LoadTiming();
            let redirect_count = if timing.HasCrossOriginRedirect() {
                0
            } else {
                timing.RedirectCount()
            };
            window
                .performance_timing
                .DidCommitNavigation(webapi::realm_global::WindowNavigationTiming {
                    url: url.to_owned(),
                    navigation_type: loader.NavigationType(),
                    redirect_count,
                    response_status: u16::try_from(loader.ResponseHTTPStatus()).unwrap_or(0),
                    content_type: loader.MimeType(),
                });
        }
        // InitializeWindow's navigation state: the committed HistoryItem
        // (named by the frame's unique name) and the Window's Navigation
        // API, after the frame's history restore state.
        loader.EnsureHistoryItemForWindow(runtime.document.borrow().GetDocument());
        self.InstallHistoryRestore(loader);
        match &window {
            // The Window's Navigation API publishes the committed entry.
            Some(window) => {
                let bindings = runtime.window_bindings.get().expect("a Window has an attached Document");
                (bindings.initialize_navigation)(window, loader.clone());
            }
            // A Document without a Window publishes its item directly
            // (RenderFrameImpl::DidCommitNavigation).
            None => {
                if let Some(item) = loader.CurrentHistoryItem() {
                    self.PublishHistoryItem(
                        &item,
                        loader.LoadType().unwrap_or(FrameLoadType::Standard),
                    );
                }
            }
        }
        // A replacement notifies local observers (render_frame_impl.cc:
        // 4201–4219) without dispatching a second browser navigation.
        if !commit.reason.IsReplacement() {
            // LocalFrameClient::DispatchDidCommitLoad.
            use browser_tracing::timeline as tl;
            tl::instant(tl::DETAIL, "FrameCommittedInBrowser", &|| {
                let mut data = frame.TraceFrameData(url);
                if let Some(generation) = self.web_client.borrow().DocumentGeneration() {
                    data["documentGeneration"] = generation.into();
                }
                tl::json!({"data":data})
            });
            self.web_client.borrow_mut().DidCommit(url);
        }
        #[cfg(feature = "inspector")]
        if let Some(tree) = frame.LocalFrameRoot() {
            let client = tree.Client().WebClient();
            let client = client.borrow();
            if let Some(observer) = client.DocumentObserver() {
                observer.frame_installed(
                    frame.state.Identity(), frame.ParentId(), url, &frame.name.borrow(),
                    loader.MimeType(), loader.LoadTiming().navigation_start.get(),
                );
            }
        }
        frame.ScheduleVisualUpdate();
    }

    fn PrepareDocumentServices(&self, url: &str) -> LoaderDocumentServices {
        let frame = self.Frame().expect("an attached LocalFrame commits its Document");
        let services = frame.PrepareDocumentServices(url);
        // DocumentLoader::CommitNavigation's
        // FrameLoader::DispatchDidClearDocumentOfWindowObject: after the
        // commit published the Document's URL and origin, before the parser
        // runs any page script, the DevTools new-document scripts run in the
        // new Window.
        let pending = self.pending_did_clear_window.borrow_mut().take();
        if let Some(window) = pending.and_then(|window| window.upgrade()) {
            frame.DidClearDocumentOfWindowObject(&window);
        }
        services
    }

    fn UpdateDocumentResources(
        &self,
        allowance: usize,
        drain_render_blocking: bool,
    ) -> io::Result<LoaderResourceReport> {
        let Some(runtime) = self.Frame().and_then(|frame| frame.CurrentDocument()) else {
            return Ok(LoaderResourceReport::default());
        };
        let progress = runtime.LoadResources(allowance, false, drain_render_blocking)?;
        if progress.needs_visual_update {
            // A finished sheet, image or font changes the Document's style or
            // paint (Document::ScheduleVisualUpdate).
            if let Some(frame) = self.Frame() {
                frame.ScheduleVisualUpdate();
            }
        }
        Ok(LoaderResourceReport {
            completed: progress.completed,
            pending_image_events: runtime.HasPendingImageEvents(),
            pending_load_blocking_images: runtime
                .Resources()
                .is_some_and(|resources| resources.HasPendingLoadBlockingImages()),
        })
    }

    fn ProcessUrlFragment(&self, should_scroll: bool) {
        if let Some(frame) = self.Frame() {
            frame.InstallFragmentAnchor(None, should_scroll, None);
        }
    }

    fn DispatchDidFinishLoad(&self) {
        let Some(frame) = self.Frame() else {
            return;
        };
        frame.state.SetIsLoading(false);
        if let Some(runtime) = frame.CurrentDocument() {
            // The parser finished with the Document's load.
            runtime
                .document
                .borrow()
                .GetDocument()
                .SetParsingState(dom::document_parser_lifecycle::DocumentParsingState::Finished);
        }
        frame.DispatchOwnerLoad();
        self.web_client.borrow_mut().DidFinishLoad();
        #[cfg(feature = "inspector")]
        if let Some(observer) = self.web_client.borrow().DocumentObserver() {
            observer.load_finished();
        }
        frame.ScheduleVisualUpdate();
    }

    fn DispatchDidFailLoad(&self, message: &str) {
        if let Some(frame) = self.Frame() {
            frame.state.SetIsLoading(false);
        }
        self.web_client.borrow_mut().DidFail(message);
    }

    /// LocalFrameClient::DidUpdateCurrentHistoryItem (FrameLoader::
    /// SaveScrollState before a navigation replaces the current item): the
    /// browser's current joint entry is refreshed from the main frame's
    /// item tree.
    fn DidUpdateCurrentHistoryItem(&self) {
        self.PublishCurrentJointEntry();
    }

    fn DidCommitSameDocumentNavigation(&self, item: &Rc<HistoryItemOwner>, load: FrameLoadType) {
        self.PublishHistoryItem(item, load);
        self.DidUpdateHistoryPosition();
    }

    fn NavigateBackForward(&self, delta: i32) {
        self.web_client.borrow_mut().DidRequestHistoryNavigation(delta);
    }

    fn SessionHistoryState(&self) -> SessionHistoryState {
        self.Frame()
            .and_then(|frame| frame.Page())
            .map(|page| page.session_history_state.get())
            .unwrap_or_default()
    }
}

/// A child frame's WebLocalFrameClient binding: what RenderFrameImpl of a
/// subframe asks the browser goes to the main frame's host client, except
/// what the browser's NavigationControllerImpl answers for a subframe
/// itself: its commit is one FrameNavigationEntry of the main frame's joint
/// entry (DidCommitChildHistory over the main item tree), and its commit,
/// load and failure are not the Page's (the host hears about the main
/// frame's alone).
pub(crate) struct SubframeWebClient {
    frame: Weak<LocalFrame>,
}

#[allow(non_snake_case)]
impl SubframeWebClient {
    pub(super) fn new(frame: &Rc<LocalFrame>) -> Self {
        Self {
            frame: Rc::downgrade(frame),
        }
    }
    /// The main frame's host client.
    fn Host(&self) -> Option<Rc<RefCell<dyn WebLocalFrameClient>>> {
        let tree = self.frame.upgrade()?.LocalFrameRoot()?;
        let main = tree.clone();
        Some(main.Client().WebClient())
    }
}

impl WebLocalFrameClient for SubframeWebClient {
    fn ClipboardAccessPolicy(&self) -> interaction::embedder::editing::ClipboardAccessPolicy {
        self.Host()
            .map(|host| host.borrow().ClipboardAccessPolicy())
            .unwrap_or_default()
    }
    fn ClipboardPermissionGranted(&self, origin: &str, write: bool, has_user_gesture: bool) -> bool {
        self.Host()
            .map(|host| host.borrow().ClipboardPermissionGranted(origin, write, has_user_gesture))
            .unwrap_or(write && has_user_gesture)
    }
    fn DidRequestDropNavigation(&mut self, request: &DropNavigationRequest) {
        if let Some(host) = self.Host() {
            host.borrow_mut().DidRequestDropNavigation(request);
        }
    }
    fn CaptureMouseEventsToWidget(&mut self, capture: bool) {
        if let Some(host) = self.Host() {
            host.borrow_mut().CaptureMouseEventsToWidget(capture);
        }
    }
    fn ReadPrimarySelection(
        &self,
    ) -> Result<
        interaction::embedder::editing::PrimaryClipboardSnapshot,
        interaction::embedder::editing::ClipboardHostError,
    > {
        self.Host()
            .ok_or(interaction::embedder::editing::ClipboardHostError::Unavailable)?
            .borrow()
            .ReadPrimarySelection()
    }
    fn ReadClipboard(
        &self,
    ) -> Result<
        interaction::embedder::editing::PrimaryClipboardSnapshot,
        interaction::embedder::editing::ClipboardHostError,
    > {
        self.Host()
            .ok_or(interaction::embedder::editing::ClipboardHostError::Unavailable)?
            .borrow()
            .ReadClipboard()
    }
    fn WriteClipboard(
        &self,
        snapshot: &interaction::embedder::editing::PrimaryClipboardSnapshot,
    ) -> Result<(), interaction::embedder::editing::ClipboardHostError> {
        self.Host()
            .ok_or(interaction::embedder::editing::ClipboardHostError::Unavailable)?
            .borrow()
            .WriteClipboard(snapshot)
    }
    fn DidRequestNavigation(&mut self, request: &NavigationRequest) {
        if let Some(host) = self.Host() {
            host.borrow_mut().DidRequestNavigation(request);
        }
    }
    fn AllowsPopupNavigation(&self) -> bool {
        self.Host()
            .is_some_and(|host| host.borrow().AllowsPopupNavigation())
    }
    fn DidRequestHistoryNavigation(&mut self, delta: i32) {
        if let Some(host) = self.Host() {
            host.borrow_mut().DidRequestHistoryNavigation(delta);
        }
    }
    /// A subframe commit is not the Page's commit.
    fn DidCommit(&mut self, _url: &str) {}
    /// NavigationControllerImpl's subframe commit: one FrameNavigationEntry
    /// of the current joint entry, published as the main frame's item tree
    /// (its new or replaced entry, never the child's item alone).
    fn DidCommitHistory(
        &mut self,
        _item: Arc<navigation_history::HistoryItemSnapshot>,
        load_type: FrameLoadType,
    ) {
        if let Some(tree) = self.frame.upgrade().and_then(|frame| frame.LocalFrameRoot()) {
            tree.DidCommitSubframeHistory(load_type);
        }
    }
    fn DidCommitChildHistory(
        &mut self,
        item: Arc<navigation_history::HistoryItemSnapshot>,
        load_type: FrameLoadType,
    ) {
        if let Some(host) = self.Host() {
            host.borrow_mut().DidCommitChildHistory(item, load_type);
        }
    }
    fn DidUpdateHistoryState(&mut self, item: Arc<navigation_history::HistoryItemSnapshot>) {
        if let Some(host) = self.Host() {
            host.borrow_mut().DidUpdateHistoryState(item);
        }
    }
    fn DidChangeFocusedElement(
        &mut self,
        old_node_id: Option<u64>,
        new_node_id: Option<u64>,
        focus_type: interaction::embedder::focus::FocusType,
    ) {
        if let Some(host) = self.Host() {
            host.borrow_mut()
                .DidChangeFocusedElement(old_node_id, new_node_id, focus_type);
        }
    }
    /// A subframe's load is not the Page's.
    fn DidFinishLoad(&mut self) {}
    /// A subframe's failed navigation reaches the host's console report.
    fn DidFail(&mut self, message: &str) {
        if let Some(host) = self.Host() {
            host.borrow_mut().DidFail(message);
        }
    }
    fn DidFailResource(&mut self, url: &str, message: &str) {
        if let Some(host) = self.Host() {
            host.borrow_mut().DidFailResource(url, message);
        }
    }
    fn DidReportScriptError(&mut self, error: &JavaScriptException) {
        if let Some(host) = self.Host() {
            host.borrow_mut().DidReportScriptError(error);
        }
    }
}

/// The parser and script client of one frame's Document
/// (Document::ScheduleLayoutTreeUpdate from parser notifications, and
/// LocalFrameClient's console reports): one type for every frame.
struct FrameScriptLoadClient(Weak<LocalFrame>);
impl FrameScriptLoadClient {
    fn Owners(&self) -> Option<(Rc<LocalFrame>, DocumentEngines)> {
        let frame = self.0.upgrade()?;
        let runtime = frame.CurrentDocument()?;
        Some((frame, runtime))
    }
}
impl ScriptLoadClient for FrameScriptLoadClient {
    #[cfg(feature = "inspector")]
    fn DidDispatchLifecycleEvent(&mut self, name: &str) {
        if name == "DOMContentLoaded" {
            // Only the main frame reports the Page's DOMContentLoaded.
            if let Some(frame) = self.0.upgrade() {
                if let Some(observer) = frame.Client().WebClient().borrow().DocumentObserver() {
                    observer.dom_content_loaded();
                }
            }
        }
    }
    fn DidPumpParser(&mut self) {
        let Some((frame, runtime)) = self.Owners() else {
            return;
        };
        // The parser has returned the same Document arena and released its
        // borrow: the Document's style and layout are dirty, and its
        // allocation/attribute lifecycle effects complete before the
        // scheduler admits queued parser or async scripts.
        runtime.MarkResourceReferencesDirty(super::ResourceReferenceDirty::ALL);
        if let Ok(owner) = runtime.document.Handle().try_borrow() {
            let lifecycle = owner.GetDocument().Lifecycle();
            lifecycle.ScheduleLayout();
            lifecycle.ScheduleVisualUpdate();
        }
        dom::attribute_lifecycle::DrainAttributeLifecycle(&runtime.document.Handle());
        frame.DrainPopupLifecycleWithoutScript();
        frame.ScheduleVisualUpdate();
    }
    fn DidPumpParserWithRuntime(
        &mut self,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
    ) {
        self.DidPumpParser();
        // The frame Window's popover / dialog lifecycle facts the parser
        // recorded run in its realm.
        if let Some(window) = self.0.upgrade().and_then(|frame| frame.DomWindow()) {
            runtime
                .WithHostRuntime(realm, &mut |runtime| {
                    window
                        .interaction
                        .DrainPopupLifecycle(runtime)
                        .unwrap_or_else(|error| std::panic::panic_any(error))
                })
                .unwrap_or_else(|error| std::panic::panic_any(error));
        }
    }
    fn DispatchStyleSheetEvent(&mut self, event: document_resources::LinkStyleEvent) {
        if let Some((_, runtime)) = self.Owners() {
            runtime.QueueStyleSheetEvent(event);
        }
    }
    fn DidApplyStyleSheet(&mut self, _: &str) {
        let Some((frame, runtime)) = self.Owners() else {
            return;
        };
        // A stylesheet first invalidates computed style. Whether it also
        // invalidates geometry is decided by the computed-style diff, as in
        // Blink's style/layout lifecycle split.
        runtime.MarkResourceReferencesDirty(super::ResourceReferenceDirty::ALL);
        if let Ok(owner) = runtime.document.Handle().try_borrow() {
            owner.GetDocument().Lifecycle().ScheduleVisualUpdate();
        }
        frame.ScheduleVisualUpdate();
    }
    fn DidReportScriptError(&mut self, error: &JavaScriptException) {
        if let Some(frame) = self.0.upgrade() {
            frame.Client().WebClient().borrow_mut().DidReportScriptError(error);
        }
    }
    fn DidFailResource(&mut self, url: &str, message: &str) {
        if let Some(frame) = self.0.upgrade() {
            frame.Client().WebClient().borrow_mut().DidFailResource(url, message);
        }
    }
}

/// The FrameLoader preparation a form submission runs on its target frame
/// before navigating (FrameLoadRequest's target resolution, parser
/// cancellation, pending JavaScript URLs and client navigation).
fn PrepareFormNavigation(
    domain: &Rc<LocalFrame>,
    source: u64,
    target: &super::NavigationTarget,
    events: &dyn interaction::embedder::navigation::DefaultActionsHost,
) -> bool {
    let Some(target) = domain.ResolveNavigationTarget(source, target) else {
        return true;
    };
    let Some(frame) = domain.FindFrame(target) else {
        return true;
    };
    let lifecycle = frame.navigation_lifecycle.clone();
    if !lifecycle.IsNavigationAllowed() {
        return false;
    }
    if let Some(document) = domain.Document(target) {
        if target == source {
            frame.CancelDocumentParsing(Some(events));
        }
        document
            .borrow()
            .GetDocument()
            .CancelPendingJavaScriptUrls();
    }
    lifecycle.ClearClientNavigation();
    true
}
impl LocalFrame {
    /// LocalFrame::FindFrameForNavigation (core/page/frame_tree.cc):
    /// reserved names and named frames, the source's subtree first.
    pub(super) fn ResolveNavigationTarget(
        &self,
        source: u64,
        target: &super::NavigationTarget,
    ) -> Option<u64> {
        use super::NavigationTarget;
        match target {
            NavigationTarget::SelfFrame => Some(source),
            NavigationTarget::Parent => {
                Some(self.FindSubframe(source).map_or(self.state.Identity(), |frame| frame.parent))
            }
            NavigationTarget::Top => Some(self.state.Identity()),
            NavigationTarget::NewContext => None,
            NavigationTarget::Named(name) => {
                fn find(parent: &LocalFrame, name: &[u16]) -> Option<u64> {
                    for frame in parent.Children() {
                        if frame.name.borrow().as_ref() == name {
                            return Some(frame.state.Identity());
                        }
                        if let Some(found) = find(&frame, name) {
                            return Some(found);
                        }
                    }
                    None
                }
                let name = name.encode_utf16().collect::<Vec<_>>();
                self.FindSubframe(source)
                    .and_then(|frame| {
                        if frame.name.borrow().as_ref() == name.as_slice() {
                            Some(frame.state.Identity())
                        } else {
                            find(&frame, &name)
                        }
                    })
                    .or_else(|| find(self, &name))
            }
        }
    }
    /// A targeted navigation from frame `source` (link, form, Location):
    /// LocalFrame::FindFrameForNavigation picks the target frame, whose
    /// FrameLoader::StartNavigation runs in a task of the target Window
    /// (HTMLFormElement::ScheduleFormSubmission's task, versioned by the
    /// target frame and the originating form). A new browsing context is the
    /// browser's: the source frame's client asks for it.
    pub(super) fn RouteTargetNavigation(
        &self,
        source: u64,
        mut request: NavigationRequest,
        scheduling: Option<interaction::output::FormSubmissionScheduling>,
        replace_history_if_self: bool,
    ) {
        let target = self.ResolveNavigationTarget(source, &request.target);
        let external = target.is_none();
        let target = target.unwrap_or(source);
        // Chromium 6c1d401fcca5 core/frame/local_frame.cc:646-692.
        // A form targeting another frame must not replace its history.
        if !external && target == source && replace_history_if_self {
            request.replace_history = true;
        }
        let Some(target_frame) = self.FindFrame(target) else {
            return;
        };
        let lifecycle = target_frame.navigation_lifecycle.clone();
        if !lifecycle.IsNavigationAllowed() {
            return;
        }
        let Some(tree) = self.LocalFrameRoot() else {
            return;
        };
        let weak_domain = Rc::downgrade(&tree);
        let generation = target_frame.generation.get();
        let document = self
            .Document(source)
            .map(|document| Rc::downgrade(&document));
        let task_token = scheduling
            .as_ref()
            .map(|scheduling| scheduling.task.clone());
        let navigate = Box::new(move || {
            let Some(domain) = weak_domain.upgrade() else {
                return;
            };
            if let Some(scheduling) = scheduling {
                let Some(document) = document.as_ref().and_then(Weak::upgrade) else {
                    return;
                };
                let valid = {
                    let owner = document.borrow();
                    let document = owner.GetDocument();
                    // html_form_element.cc:942-952 checks attachment just after
                    // formdata. The posted Frame task owns the prepared request
                    // (frame.cc:639-653), even after script removes the form.
                    scheduling.task.IsCurrent()
                        && document.Token() == scheduling.document_token
                        && document.IsActive()
                };
                if !valid {
                    return;
                }
            }
            if external {
                // ChromeClient::CreateWindow through the source frame's
                // client (the browser creates the new browsing context).
                if let Some(frame) = domain.FindFrame(source) {
                    frame.Client().WebClient().borrow_mut().DidRequestNavigation(&request);
                }
            } else if let Some(frame) = domain.FindFrame(target) {
                // The task's frame is still the one it was posted for.
                if frame.generation.get() != generation || frame.Page().is_none() {
                    return;
                }
                let load = if request.replace_history {
                    FrameLoadType::ReplaceCurrentItem
                } else {
                    FrameLoadType::Standard
                };
                request.target = NavigationTarget::SelfFrame;
                frame.StartNavigation(request, load);
            }
        });
        // Frame::ScheduleFormSubmission (frame.cc:639-668): a cancellable
        // task on the target frame's kDOMManipulation runner, its body in
        // that frame's Interaction task queue until the Page's task queue
        // runs the handle back (InteractionMutation::RunTask). A new
        // browsing context's task posts on the source frame (the target
        // here) without replacing that frame's pending form task.
        let Some(frame_interaction) = target_frame
            .CurrentDocument()
            .and_then(|document| document.Interaction())
        else {
            return;
        };
        let body = interaction::embedder::navigation::FrameNavigationLifecycle::FormSubmissionTask(
            task_token, navigate,
        );
        let Ok(handle) = frame_interaction.PostCancellableTask(
            interaction::embedder::frame::doors::FrameTaskType::DOMManipulation,
            body,
            std::time::Duration::ZERO,
        ) else {
            // A frame that left its Page runs no task.
            return;
        };
        if !external {
            if let Some(replaced) = lifecycle.SetFormSubmissionTask(handle) {
                frame_interaction.CancelTask(replaced);
            }
        }
    }
    /// A BeginMainFrame is a rendering opportunity for every attached child
    /// LocalFrame. A painted frame's loader takes it at its paint commit
    /// (LocalFrame::CommitPaint); a frame this update does not paint (not yet
    /// laid out, throttled, or committed after the Page's last paint) takes
    /// it here for subsequent stylesheet render-blocking decisions.
    pub(super) fn DidBeginRenderingForUnpaintedFrames(&self) {
        for frame in self.Descendants() {
            let painted = frame.CurrentDocument().is_some_and(|doc| {
                frame.DidFirstLayout() && !frame.ShouldSkipLifecycle(&doc)
            });
            if !painted {
                frame.Loader().DidBeginRendering();
            }
        }
    }
    /// A child frame has a provisional or loading navigation
    /// (LocalFrame::IsLoading).
    pub(super) fn HasPendingNavigations(&self) -> bool {
        self.Descendants().into_iter().any(|frame| {
            let loader = frame.Loader();
            loader.HasProvisionalNavigation()
                || loader.IsLoading()
                || frame.HasPendingJavaScriptUrls()
        })
    }
    /// One host task turn of every child frame's FrameLoader, in frame-tree
    /// order (the main frame's runs from the Page's task turn): a
    /// provisional navigation starts, as the browser's commit enters the
    /// renderer as a new task, then the committed DocumentLoader advances;
    /// the frame's Window runs its task turn after its loader.
    pub(super) fn RunChildLoaderTaskTurns(self: &Rc<Self>, milliseconds: f64) -> io::Result<()> {
        // FramesInTreeOrder starts at the main frame.
        for frame in self.FramesInTreeOrder().into_iter().skip(1) {
            let _frame = browser_tracing::timeline::enter(frame.state.Identity(), self.state.Identity());
            if let Err(error) = frame.RunChildLoaderTaskTurn(milliseconds) {
                let loader = frame.Loader();
                // A child frame's failed load is that frame's, never the
                // Page's: DocumentLoader::LoadFailed / FrameLoader::
                // DidFailNavigation (document_loader.cc,
                // frame_loader.cc) stop only this frame's loaders and
                // report through its LocalFrameClient, and the browser
                // commits an error page into that frame alone. A
                // navigation failure is already recorded and reported by
                // the FrameLoader (RecordFailure); any other failure of
                // the turn stops the frame's loading here.
                browser_tracing::instant_with_text(
                    "navigation",
                    "ChildFrameLoadFailed",
                    &error.to_string(),
                    &[],
                );
                if loader.HasProvisionalNavigation() || loader.IsLoading() {
                    loader.StopAllLoaders();
                    frame.Client().WebClient().borrow_mut().DidFail(&error.to_string());
                }
            }
        }
        Ok(())
    }
}

impl LocalFrame {
    /// LocalDOMWindow::DispatchLoadEvent (local_dom_window.cc:2345–2351).
    /// The owner's event also runs when FrameLoader::Init has suppressed
    /// the browser's finish notification for an initial empty Document.
    pub(super) fn DispatchOwnerLoad(&self) {
        // HTMLFrameOwnerElement::DispatchLoad: the owner element's load event
        // in the parent, releasing the parent's load-event delay after it.
        if let Some(owner) = self.state.Owner() {
            let delay = self.Loader().TakeParentLoadEventDelay();
            // The parent's Window posts the owner's load event.
            let parent_window = self
                .Parent()
                .and_then(|parent| parent.DomWindow());
            if let Some(window) = parent_window {
                window.DispatchOwnerLoadEvent(owner.Id(), delay);
            }
        }
    }

    fn RunChildLoaderTaskTurn(self: &Rc<Self>, milliseconds: f64) -> io::Result<()> {
        if self.NeedsJavaScriptUrlTask() {
            let generation = self.generation.get();
            self.ExecuteJavaScriptUrls()?;
            // A replacement already drove its own loader and resources.
            // Pending external scripts resume on the next frame task.
            if self.generation.get() != generation
                || self.state.Lifecycle().GetState()
                    != dom::frame_lifecycle::FrameLifecycleState::Attached
            {
                return Ok(());
            }
        }
        let loader = self.Loader();
        // A frame's DocumentLoader keeps advancing from the provisional
        // navigation's start (FrameLoader::StartNavigation) through its
        // response and commit (DocumentLoader::CommitNavigation) to the
        // load's end: the network loader delivers to it whether or not a
        // Document has committed yet. BeginProvisionalNavigation takes
        // the provisional entry and PrepareForDocumentNavigation clears
        // the committed flag, so between the request and the commit only
        // FrameLoader::IsLoading says the navigation is in flight;
        // without it the child's response is never consumed and the
        // frame (and its parent's load event) never completes.
        let navigating = loader.HasProvisionalNavigation() || loader.IsLoading();
        let active = navigating || loader.Query().HasCommittedDocument();
        if active {
            loader.RunTaskTurn(milliseconds)?;
        }
        // ImageLoader::UpdateFromElement (image_loader.cc:616-676) also
        // runs after load. Give this Document the main frame's bounded
        // resource turn without polling twice on a commit.
        if !navigating && self.CurrentDocument().is_some_and(|doc| doc.HasPendingResources()) {
            loader.Client().UpdateDocumentResources(1, false)?;
        }
        if let Some(window) = self.DomWindow() {
            window.RunTaskTurn(milliseconds);
        }
        Ok(())
    }

    /// FrameLoader::StartNavigation -> LocalFrameClient::BeginNavigation for
    /// this frame's own navigation (`request.target` is the frame itself):
    /// one entry for script, anchor, form, Location and Navigation API
    /// requests of every frame.
    pub(crate) fn StartNavigation(&self, request: NavigationRequest, load_type: FrameLoadType) {
        // FrameLoader::StartNavigation: a detached frame does not navigate.
        if self.state.Lifecycle().GetState()
            != dom::frame_lifecycle::FrameLifecycleState::Attached
        {
            return;
        }
        // FrameLoader::StartNavigation's javascript: branch
        // (frame_loader.cc:880-911): evaluated in this frame, never sent to
        // the browser. Under any policy but the current tab it does nothing.
        if super::javascript_url::IsJavaScriptURL(&request.request.url) {
            if request.host.as_ref().is_none_or(|host| {
                host.policy
                    == interaction::embedder::navigation::NavigationPolicy::kNavigationPolicyCurrentTab
            }) {
                self.ProcessJavaScriptUrl(&request.request.url);
            }
            return;
        }
        self.Client().BeginNavigation(request, load_type);
    }
    /// FrameLoader::StartNavigation of a frame with an owner element for
    /// `request`: the URL completed against the frame's Document, its fetch
    /// context's referrer policy and the owner's current policy
    /// (loader::ChildFrameNavigation).
    pub(crate) fn StartFrameOwnerNavigation(&self, request: URLRequest, load_type: FrameLoadType) {
        let (Some(parent), Some(runtime), Some(owner)) = (
            self.owner_document.upgrade(),
            self.CurrentDocument(),
            self.state.Owner(),
        ) else {
            return;
        };
        let policy = {
            let parent = parent.borrow();
            let doc = parent.GetDocument();
            let Some(policy) = doc
                .FindNodeById(owner.Id())
                .and_then(|node| doc.FrameOwnerPolicy(node))
            else {
                return;
            };
            policy
        };
        let Some(resources) = runtime.Resources() else {
            return;
        };
        let navigation = loader::ChildFrameNavigation(
            owner,
            policy,
            runtime.document.borrow().GetDocument(),
            resources.ReferrerPolicy(),
            request,
            load_type,
        );
        self.StartOwnerNavigation(navigation);
    }
    /// HTMLFrameOwnerElement's navigation of this frame (Frame::Navigate):
    /// the parent Document's load event waits for the child
    /// (IncrementLoadEventDelayCount), a pending history restore replaces
    /// the owner's request, and the frame's FrameLoader records the
    /// navigation, committing an initial empty response synchronously.
    pub(super) fn StartOwnerNavigation(&self, mut navigation: FrameOwnerNavigation) {
        let _frame = browser_tracing::timeline::enter(self.state.Identity(), browser_tracing::timeline::frame().root);
        // FrameLoader::StartNavigation's javascript: branch
        // (frame_loader.cc:880-911): the owner's javascript: src runs in this
        // frame's Document; no provisional load or load-event delay starts.
        if super::javascript_url::IsJavaScriptURL(navigation.request.url.AsStr()) {
            self.ProcessJavaScriptUrl(navigation.request.url.AsStr());
            return;
        }
        let loader = self.Loader();
        let parent = self.owner_document.upgrade();
        if !loader.HasParentLoadEventDelay() {
            if let Some(parent) = &parent {
                let parent = parent.borrow();
                let doc = parent.GetDocument();
                loader.SetParentLoadEventDelay(Some(
                    doc.LoadEventDelayCounterForDocument(doc.RootHandle()).Acquire(),
                ));
            }
        }
        self.RestoreChildNavigation(&mut navigation);
        let parent = parent.map_or_else(Weak::new, |parent| Rc::downgrade(&parent.Handle()));
        loader.StartNavigation(loader::ProvisionalNavigation::ForFrameOwner(navigation, parent));
        self.ScheduleVisualUpdate();
    }
    /// FrameLoader::StopAllLoaders and LocalDOMWindow::Reset for a frame
    /// that stops (its removal): the provisional and committed loads stop
    /// and the Document's Window is retired.
    pub(super) fn StopNavigation(&self) {
        if let Some(loader) = self.loader.get() {
            loader.StopAllLoaders();
        }
        let window = self.CurrentDocument().and_then(|runtime| runtime.TakeWindow());
        if let Some(window) = window {
            window
                .document
                .borrow()
                .GetDocument()
                .SetLifecycleActive(false);
            window.Retire();
        }
    }
    /// The frame's script load client (its Window's parser and dynamic
    /// scripts report here).
    pub(crate) fn ScriptLoadClient(&self) -> Rc<RefCell<dyn ScriptLoadClient>> {
        let frame = self
            .FindFrame(self.state.Identity())
            .map_or_else(Weak::new, |frame| Rc::downgrade(&frame));
        Rc::new(RefCell::new(FrameScriptLoadClient(frame)))
    }
    /// document_loader.cc CommitNavigation -> InitializeWindow /
    /// InstallNewDocument, in one order for every frame: the Document the
    /// Loader created for this commit gets its fetcher and engines
    /// (PrepareDocument) while the previous Document is current; the
    /// previous Document retires and the new one is installed
    /// (InstallPreparedDocument); the frame's Interaction attaches
    /// (DidAttachDocument; WindowInit takes it); then the Window is created
    /// or reused (WindowAgent::InitializeWindow), bootstrapped and published
    /// before the parser or any author script runs.
    pub(super) fn CommitNewDocument(
        self: &Rc<Self>,
        commit: &LoaderCommitRequest,
        synchronous_empty: bool,
    ) -> io::Result<Option<loader::LoaderDocumentWindowInstallation>> {
        let created = commit
            .document
            .as_deref()
            .ok_or_else(|| io::Error::other("a commit installs the Loader-created Document"))?;
        let previous = self
            .CurrentDocument()
            .ok_or_else(|| io::Error::other("a LocalFrame always has a Document"))?;
        let page = self.Page().ok_or_else(|| io::Error::other("detached frame"))?;
        let engines = previous.for_document(
            created.document.clone(), page.layout_allocator.clone(),
        )?;
        // NavigationPolicyContainerBuilder::ComputeInheritedPolicies
        // (navigation_policy_container_builder.cc:264-276) clones the parent
        // policies for srcdoc, including the referrer policy
        // (policy_container_host.cc:215-220). Install that value before parsing.
        // The iframe attribute governs its navigation, not the new document.
        if let ("about:srcdoc", Some(id), false) =
            (commit.url.as_str(), self.ParentId(), commit.reason.IsReplacement())
        {
            let parent = self
                .LocalFrameRoot()
                .and_then(|tree| tree.Resources(id))
                .ok_or_else(|| io::Error::other("detached srcdoc parent"))?;
            commit.resources.Context().SetReferrerPolicy(parent.ReferrerPolicy());
        }
        let resources = DocumentEngines::CreateFetcher(self, &engines, commit.resources.clone());
        let runtime = self
            .PrepareDocument(engines, resources, created.credentialless)
            .map_err(|error| io::Error::other(format!("{error:?}")))?;
        // The previous Document's EventHandler releases the widget's mouse
        // capture before it leaves.
        if let Some(interaction) = previous.Interaction() {
            interaction
                .Apply(
                    interaction::mutation::InteractionMutation::CaptureMouseEventsToWidget(false),
                    interaction::mutation::TurnScope::Document(&previous.document.Handle()),
                )
                .unwrap_or_else(|error| panic!("{error}"));
        }
        // DocumentLoader::ShouldReuseDOMWindow reads the replaced Document's
        // Window; it leaves that Document before the new one is installed.
        let previous_window = previous.TakeWindow();
        drop(previous);
        let disposition = created.window_choice.Disposition();
        let reuse_window = created.ReusesInitialWindow();
        self.InstallPreparedDocument(runtime.clone(), reuse_window);
        self.DidAttachDocument(&runtime);
        // LocalWindowProxy::UpdateDocument (local_window_proxy.cc:537-541).
        // An uninitialized child proxy needs no script context to parse an
        // empty response. The first contentDocument / contentWindow access
        // creates it via EnsureWindowInHost in the caller's running runtime.
        let window = if synchronous_empty && previous_window.is_none() {
            None
        } else {
            self.InitializeWindow(&runtime, previous_window, disposition)?
        };
        if let Some(window) = &window {
            runtime.SetWindow(window.clone());
        }
        Ok(Some(loader::LoaderDocumentWindowInstallation {
            script_executor: window.map(|window| Rc::downgrade(&window) as loader::ScriptExecutor),
        }))
    }
    /// The committed Document's parser services (DocumentLoader::
    /// StartLoadingResponse hands the body to this Document's parser).
    fn PrepareDocumentServices(self: &Rc<Self>, url: &str) -> LoaderDocumentServices {
        let runtime = self
            .CurrentDocument()
            .expect("the committed Document is the frame's current Document");
        runtime.document.Apply(document::DocumentInput::EnsureNavigationOrigin(url));
        runtime.CancelImageEvents();
        // The new Document's layout is not current.
        self.ApplyInvalidation(foundation::LifecycleInvalidation {
            layout: true,
            ..Default::default()
        });
        if runtime.style.is_none() {
            return LoaderDocumentServices {
                document: runtime.document.Handle(),
                parser: Box::new(script_runner::document_pipeline::HTMLParserServices(
                    self.ScriptLoadClient(),
                )),
            };
        }
        FrameDocumentServices(
            runtime.document.Handle(),
            runtime.Resources().expect("a committed Document has its fetcher"),
            match runtime.Window() {
                Some(window) => {
                    let bindings = runtime.window_bindings.get().expect("a Window has an attached Document");
                    (bindings.parser_client)(&window)
                }
                None => ParserClient::Frame(self.ScriptLoadClient()),
            },
            Rc::downgrade(self),
        )
    }
}

/// The committed Document's parser services, for any frame: its
/// ResourceFetcher, its Window's script services (none without scripting),
/// and HTMLLinkElement's render-blocking media evaluation over the frame's
/// media values (LocalFrame::MediaValues) with the Page's color-scheme and forced-colors state (the
/// same evaluator style resolution uses).
fn FrameDocumentServices(
    document: Rc<RefCell<DOM>>,
    resources: Rc<DocumentResourceFetcher>,
    client: ParserClient,
    frame: Weak<LocalFrame>,
) -> LoaderDocumentServices {
    LoaderDocumentServices {
        document,
        parser: Box::new(ParserServices {
            resources,
            client,
            render_blocking_media_matches: Rc::new(move |condition| {
                let Some(values) = frame.upgrade().and_then(|frame| frame.MediaValues()) else {
                    return false;
                };
                let evaluator =
                    style::parsed_style_sheet::CachedMediaQueryEvaluator::FromCachedData(&values);
                let queries = style::parser::media_query_parser::ParseMediaQuerySet(condition);
                evaluator.EvalSet(&queries)
            }),
        }),
    }
}

impl DocumentEngines {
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

#[allow(non_snake_case)]
impl LocalFrame {
    // Chromium 6c1d401fcca5, core/dom/document.cc:4028-4058. The parser
    // and Document borrows must end before readystatechange re-enters JS.
    fn CancelDocumentParsing(
        &self,
        events: Option<&dyn interaction::embedder::navigation::DefaultActionsHost>,
    ) {
        use dom::document_parser_lifecycle::CancelParsingStage;
        let Some(doc) = self.CurrentDocument() else { return };
        let mut cancellation = doc.document.borrow().GetDocument().BeginCancelParsing(true);
        loop {
            match cancellation.Next() {
                CancelParsingStage::RegisterParserAbortedStickyFeature => {
                    self.navigation_lifecycle.RegisterParserAbortedStickyFeature()
                }
                CancelParsingStage::ReadyStateChanged => {
                    if let Some(events) = events {
                        events.DispatchReadyStateChanged();
                    } else if let Some(engine) = doc.Interaction() {
                        engine.DispatchReadyStateChanged(&doc.document.Handle());
                    }
                }
                CancelParsingStage::CancelledHttpRefresh => {}
                CancelParsingStage::Done => break,
            }
        }
    }

    /// LocalDOMWindow::stop, FrameLoader::StopAllLoaders (frame_loader.cc:
    /// 1384-1424), Frame::CancelFormSubmission (frame.cc:656-658).
    pub(super) fn StopAllLoaders(
        &self,
        events: Option<&dyn interaction::embedder::navigation::DefaultActionsHost>,
    ) {
        use dom::document_parser_lifecycle::PageDismissalType;
        use interaction::embedder::navigation::FrameNavigationDisabler;
        let lifecycle = &self.navigation_lifecycle;
        if !lifecycle.IsNavigationAllowed()
            || self.CurrentDocument().is_some_and(|doc| {
                doc.document.borrow().GetDocument().PageDismissalEventBeingDispatched()
                    != PageDismissalType::NoDismissal
            })
        {
            return;
        }
        let _disabler = FrameNavigationDisabler::new(lifecycle.clone());
        for child in self.Children() {
            child.StopAllLoaders(None);
        }
        self.CancelDocumentParsing(events);
        self.Loader().StopAllLoaders();
        lifecycle.ClearClientNavigation();
        if let Some(task) = lifecycle.TakeFormSubmissionTask() {
            if let Some(engine) = self.CurrentDocument().and_then(|doc| doc.Interaction()) {
                engine.CancelTask(task);
            }
        }
    }

    /// FrameLoader's form-submission preconditions for a submission this
    /// frame's form targets (frame_loader.cc ScheduleFormSubmission).
    pub(crate) fn PrepareFormNavigation(
        &self,
        target: &super::NavigationTarget,
        events: &dyn interaction::embedder::navigation::DefaultActionsHost,
    ) -> bool {
        let Some(domain) = self.LocalFrameRoot() else {
            return false;
        };
        PrepareFormNavigation(&domain, self.state.Identity(), target, events)
    }
}
