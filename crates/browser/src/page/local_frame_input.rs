//! LocalFrame input assembly: the Page-side bodies of the ChromeClient /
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
        self.MainFrame().WebClient().borrow_mut().DidRequestDropNavigation(&request);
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
    /// One turn of `token`'s Interaction with the frame Window's listeners
    /// in scope (`PageState::WithFrameTurn`): `run` gets the frame's
    /// Interaction scoped to the Window's ScriptState.
    pub(super) fn WithInputListeners<T>(
        &self,
        token: u64,
        run: impl FnOnce(&interaction::Interaction<'_>, &interaction::mutation::InteractionDocument) -> T,
    ) -> Option<T> {
        let page = self.main_frame.Page()?;
        page.WithFrameTurn(token, |engine, document, script| {
            let delegate = engine.Frame(&token)?;
            Some(match script {
                Some(script) => run(&delegate.WithScriptInvocation(script), document),
                None => run(&delegate, document),
            })
        })
        .flatten()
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
        page.WithFrameTurn(token, |engine, document, script| {
            engine.Apply(
                token,
                mutation,
                interaction::mutation::TurnScope::Document(document).WithScript(script),
            )
        })
        .unwrap_or(Err(interaction::output::InteractionError::DetachedFrame))
    }
    /// The form submissions the root EventHandler's input turn prepared in a
    /// child frame complete after the turn's fragment borrow, in that
    /// frame's Window (InteractionEngine::CompleteFormSubmissions).
    pub(super) fn CompleteChildInputEffects(&self) {
        let Some(page) = self.main_frame.Page() else {
            return;
        };
        let frames: Vec<u64> = self.frames.borrow().keys().copied().collect();
        for token in frames {
            if !page.interaction_engine.HasPendingFormSubmissions(token) {
                continue;
            }
            page.WithFrameTurn(token, |engine, document, script| {
                engine
                    .CompleteFormSubmissions(
                        token,
                        interaction::mutation::TurnScope::Document(document).WithScript(script),
                    )
                    .unwrap_or_else(|error| std::panic::panic_any(error));
            });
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

