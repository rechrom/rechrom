///! LocalFrame input assembly: the Page-side bodies of the ChromeClient /
//! LocalFrameClient calls DragController and FileInputType make for any
//! frame (system drag, directory drops, dropped-URL navigation, plugin
//! keyboard focus), the frame's input bindings and its effect routing.
//! EventHandler, DragController, user activation and hit testing are
//! Interaction's; Document/Interaction/Layout owners stay resident in the
//! same Page domain.
use super::local_frame::{LocalFrame, FrameTree};
use super::*;

impl PageState {
    /// ChromeClient::StartDragging (chrome_client.h; DragController::
    /// DoSystemDrag) for a drag any frame of this Page started.
    pub(super) fn StartDragging(
        &self,
        request: interaction::embedder::drag::SystemDragRequest,
    ) -> interaction::embedder::drag::SystemDragSupport {
        let result = self.view_client.borrow().StartSystemDrag(request);
        result
    }
    /// DragController::PerformDrag's navigation of the local root to a
    /// dropped URL (drag_controller.cc: a FrameLoadRequest with no origin
    /// window, so the request carries a fresh opaque requestor origin), the
    /// first URL in the foreground and later URLs in the background.
    pub(super) fn NavigateDroppedURL(&self, url: &str, foreground: bool, user_activation: bool) {
        let Some(main) = self.FrameTree().main_frame.CurrentDocument() else {
            return;
        };
        let origin = main
            .document
            .borrow()
            .GetDocument()
            .SecurityContext()
            .Origin()
            .DeriveNewOpaqueOrigin();
        let request = DropNavigationRequest {
            request: URLRequest {
                url: url.to_owned(),
                navigation: Some(navigation_history::NavigationRequestMetadata {
                    load_type: navigation_history::FrameLoadType::Standard,
                    history_item: None,
                    back_entries: Arc::from([]),
                    forward_entries: Arc::from([]),
                    navigation_api_state: None,
                    navigation_type: navigation_history::WebNavigationType::Other,
                    is_browser_initiated: false,
                    had_transient_user_activation: user_activation,
                    requestor_origin: Some(navigation_history::RequestorOrigin::Opaque(
                        origin.OpaqueNonce().expect("unique opaque drop origin"),
                    )),
                    propagated_text_fragment_token: None,
                    internal_scroll_to_text_fragment: None,
                }),
                ..Default::default()
            },
            foreground,
        };
        self.client.borrow_mut().DidRequestDropNavigation(&request);
    }
    /// WebPluginContainerImpl::SupportsKeyboardFocus of the plugin `owner`
    /// hosts (HTMLPlugInElement::SupportsFocus); None without a plugin
    /// instance.
    pub(super) fn PluginSupportsKeyboardFocus(&self, owner: dom::Node) -> Option<bool> {
        match self.plugins.LookupPlugin(owner) {
            crate::plugin_registry::PluginInstanceLookup::Unsupported => None,
        }
    }
}

impl LocalFrame {
    /// ChromeClient::EnumerateChosenDirectory for FileInputType's
    /// webkitdirectory drop on the file input `target` of this frame's
    /// Document: the request is the latest for its input, and its reply
    /// (`Page::DirectoryFilesChosen`) returns to that Document.
    pub(super) fn EnumerateDroppedDirectory(
        &self,
        target: u64,
        directory: Arc<fileapi::File>,
    ) -> bool {
        let (Some(doc), Some(state)) = (self.CurrentDocument(), self.Page()) else {
            return false;
        };
        static NEXT_REQUEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let request_id = NEXT_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let document_identity = doc
            .document
            .borrow()
            .GetDocument()
            .RootHandle()
            .Identity();
        doc.directory_drop_requests
            .borrow_mut()
            .insert(target, request_id);
        let accepted =
            state
                .view_client
                .borrow()
                .EnumerateDroppedDirectory(DirectoryEnumerationRequest {
                    request_id,
                    document_identity,
                    target,
                    directory,
                });
        if !accepted {
            doc.directory_drop_requests.borrow_mut().remove(&target);
        }
        accepted
    }
}

impl FrameDocument {
    pub(super) fn BindNativeInput(
        self: &Rc<Self>,
        frame: &Rc<LocalFrame>,
        engine: &interaction::Interaction<'static>,
    ) {
        // SelectType's host: the frame's client bound to this Document (it
        // may still be prepared; LocalFrame::DidAttachDocument runs first).
        FrameClient::ForPreparedDocument(frame, self).InstallSelectControlHost(engine, self);
        // The frame's scrollbar controls, bound to this Document (it may not
        // be the frame's current Document yet).
        let client = FrameClient::ForPreparedDocument(frame, self);
        engine.Bind(interaction::mutation::InteractionBinding::PointerInput {
            controls: client.clone(),
        });
        // The frame's identity and its tree's FrameHost (lifecycle, the
        // borrowed FrameView, Layout mutation and scroll routing).
        if let Some(binding) = super::frame_view_host::FrameViewHost::Binding(frame) {
            engine.Bind(interaction::mutation::InteractionBinding::FrameHost(binding));
        }
        // The frame's ChromeClient, LocalFrameClient and FrameScheduler.
        engine.Bind(interaction::mutation::InteractionBinding::FrameClients(
            client.FrameClients(),
        ));
    }
    pub(super) fn CompleteNoScriptFormSubmissions(
        self: &Rc<Self>,
        frame: &Rc<LocalFrame>,
        engine: &interaction::Interaction<'_>,
    ) {
        if self.Window().is_some() {
            return;
        }
        let Some(owner) = self.frame_interaction.get() else {
            return;
        };
        loop {
            let Some(submission) = owner.pending_submissions.borrow_mut().pop_front() else {
                break;
            };
            if !frame.IsCurrentRuntime(self) {
                break;
            }
            // Document::UpdateStyleAndLayout for this Document, its
            // ancestors' first.
            if let Some(page) = frame.Page() {
                page.UpdateStyleAndLayoutForFrameOrFail(frame.state.Identity());
            }
            let document = self.document.Handle();
            let prepared = {
                let layout = self.layout.borrow();
                layout.Query().Output().map(|output| {
                    engine.ResumeFormSubmission(
                        &document,
                        submission.token,
                        interaction::embedder::editing::PreparedEditingGeometry::new(
                            output,
                        ),
                    )
                })
            };
            match prepared {
                Some(Ok(Some(interaction::output::PrepareFormEntryListResult::Ready(
                    pending,
                )))) => engine.FinishFormSubmission(&document, pending, submission.parameters),
                Some(Ok(None)) => {}
                Some(Err(error)) => frame.ApplyFrameInteractionEffect(
                    self,
                    &owner.pending_submissions,
                    interaction::output::InteractionEffect::FormSubmissionError(error),
                ),
                _ => {
                    if let Some(page) = frame.Page() {
                        page.client
                            .borrow_mut()
                            .DidFail("form submission has no prepared child layout output");
                    }
                }
            }
        }
    }
}

impl LocalFrame {
    pub(super) fn ApplyFrameInteractionEffect(
        &self,
        runtime: &Rc<FrameDocument>,
        pending: &Rc<RefCell<std::collections::VecDeque<interaction::output::PreparedFormSubmission>>>,
        effect: interaction::output::InteractionEffect,
    ) {
        let Some(domain) = self.Tree() else {
            return;
        };
        let Some(page) = self.Page() else {
            return;
        };
        match effect {
            interaction::output::InteractionEffect::MouseClickActivation { target_node_id } => {
                let document = runtime
                    .document
                    .borrow()
                    .GetDocument()
                    .RootHandle()
                    .Identity();
                page.view_client
                    .borrow_mut()
                    .DidDispatchClick(document, target_node_id);
            }
            interaction::output::InteractionEffect::SignalCloseWatchers => {
                domain.WithInputListeners(self.state.Identity(), |engine, document| {
                    engine
                        .SignalCloseWatchers(document)
                        .unwrap_or_else(|error| std::panic::panic_any(error))
                });
            }
            // Frame::NotifyUserActivationInFrameTree's history half and
            // LocalFrame::ConsumeHistoryUserActivation walk the frame tree in
            // Interaction.
            interaction::output::InteractionEffect::NotifyHistoryUserActivation(now) => page
                .interaction_engine
                .EventHandling()
                .Page()
                .NotifyHistoryUserActivation(self.state.Identity(), now),
            interaction::output::InteractionEffect::ConsumeHistoryUserActivation => page
                .interaction_engine
                .EventHandling()
                .Page()
                .ConsumeHistoryUserActivation(self.state.Identity()),
            interaction::output::InteractionEffect::PrepareFormSubmission(submission) => {
                pending.borrow_mut().push_back(submission)
            }
            interaction::output::InteractionEffect::SubmitForm {
                parameters,
                entries,
            } => {
                let url = runtime
                    .document
                    .borrow()
                    .GetDocument()
                    .DocumentURL()
                    .to_owned();
                match crate::form_submission::BuildRequest(&url, &parameters, &entries) {
                    Ok(Some(request)) => domain.RouteTargetNavigation(
                        self.state.Identity(),
                        request,
                        parameters.scheduling.clone(),
                    ),
                    Ok(None) => {}
                    Err(error) => page.client.borrow_mut().DidFail(&error.to_string()),
                }
            }
            interaction::output::InteractionEffect::FormSubmissionError(error) => {
                if !matches!(
                    error,
                    interaction::output::FormDataAdmission::StaleSubmission { .. }
                ) {
                    page.client
                        .borrow_mut()
                        .DidFail(&format!("form submission: {error:?}"));
                }
            }
            interaction::output::InteractionEffect::CaptureMouseEventsToWidget(capture) => {
                page.client.borrow_mut().CaptureMouseEventsToWidget(capture)
            }
        }
    }
}

impl FrameTree {
    /// The host close-listener endpoint is registered exactly while at least
    /// one watcher is enabled. Clone the endpoint before synchronous dispatch.
    pub(super) fn SignalCloseWatchers(&self, token: u64) -> bool {
        let Some(document) = self.Document(token) else {
            return false;
        };
        let listener = document
            .borrow()
            .GetDocument()
            .PopupLifecycleState()
            .close_watcher_stack
            .close_listener
            .clone();
        if let Some(listener) = listener {
            listener();
            true
        } else {
            false
        }
    }
    pub(super) fn WithInputListeners<T>(
        &self,
        token: u64,
        run: impl FnOnce(&interaction::Interaction<'_>, &interaction::mutation::InteractionDocument) -> T,
    ) -> Option<T> {
        let engine = self.FocusInteraction(token)?;
        let document = self.Document(token)?.Handle();
        // LocalFrame::DomWindow of the frame, the main frame's included.
        let window = self
            .FrameOrMain(token)
            .and_then(|frame| frame.DomWindow())
            .filter(|window| Rc::ptr_eq(&window.document.Handle(), &document));
        let Some(owner) = window.as_ref().map(|window| window.interaction.clone()) else {
            return Some(run(&engine, &document));
        };
        let script = self.script_factory.get()?.script.upgrade()?;
        let realm = window
            .as_ref()
            .and_then(|window| window.realm.clone())
            .unwrap_or_else(|| script.borrow().Realm().clone());
        let mut script = script.borrow_mut();
        let mut run = Some(run);
        let mut result = None;
        let invocation = script.RuntimeMut().WithHostRuntime(&realm, &mut |runtime| {
            result = Some(owner.WithScriptRuntime(runtime, |scoped| {
                run.take().expect("one child input invocation")(scoped, &document)
            }));
        });
        invocation.unwrap_or_else(|error| std::panic::panic_any(error));
        result
    }
    /// Runs one engine turn for `token` with that frame's listeners in scope.
    pub(super) fn AdvanceInteraction(
        &self,
        token: u64,
        mutation: interaction::mutation::InteractionMutation<'_>,
    ) -> Result<interaction::output::InteractionResult, interaction::output::InteractionError>
    {
        let page = self
            .main_frame
            .Page()
            .ok_or(interaction::output::InteractionError::DetachedFrame)?;
        let document = self
            .Document(token)
            .ok_or(interaction::output::InteractionError::DetachedFrame)?
            .Handle();
        page.interaction_engine.Advance(
            &token,
            mutation,
            interaction::mutation::TurnScope {
                document: &document,
                fragments: None,
            },
            &mut FrameDispatchHost {
                domain: self,
                token,
            },
        )
    }
    /// Complete explicit document effects after the root EventHandler has
    /// synchronously routed input. This lends the originating realm only;
    /// target selection and event/default processing stay in Interaction.
    pub(super) fn CompleteChildInputEffects(&self) {
        let frames = self.frames.borrow().values().cloned().collect::<Vec<_>>();
        for frame in frames {
            let Some(runtime) = frame.runtime.borrow().clone() else {
                continue;
            };
            let owner = runtime.frame_interaction.get().expect("child input owner");
            if owner.pending_submissions.borrow().is_empty() {
                continue;
            }
            let window = runtime.Window();
            if let Some(window) = window {
                self.WithInputListeners(frame.state.Identity(), |engine, _| {
                    window.interaction.CompleteFormSubmissions(engine)
                });
            } else if let Some(engine) = runtime.Interaction() {
                runtime.CompleteNoScriptFormSubmissions(&frame, &engine);
            }
        }
    }
    pub(super) fn TakeChildUnbufferedInputRequest(&self) -> bool {
        let mut requested = false;
        for frame in self.frames.borrow().values() {
            if let Some(engine) = self.FocusInteraction(frame.state.Identity()) {
                requested |= engine.TakeUnbufferedInputRequest();
            }
        }
        requested
    }
}

/// `DispatchHost` for one LocalFrame: enters the frame's Window realm so its
/// DOM listeners are in scope for the whole turn.
pub(super) struct FrameDispatchHost<'a> {
    pub(super) domain: &'a FrameTree,
    pub(super) token: u64,
}

impl interaction::mutation::DispatchHost for FrameDispatchHost<'_> {
    fn RunWithListeners(
        &mut self,
        _frame: &interaction::Interaction<'static>,
        turn: &mut dyn FnMut(&interaction::Interaction<'_>),
    ) {
        self.domain
            .WithInputListeners(self.token, |scoped, _| turn(scoped));
    }
}
