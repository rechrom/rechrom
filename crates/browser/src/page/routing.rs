//! Page effect routing: DOM mutations, interaction outputs and animation
//! outputs to their engines. Every frame's Interaction emits through the
//! Page's one sink (`PageState::ApplyInteractionOutput`, the
//! `InteractionEngine`'s output) with its frame id; a turn the embedder
//! starts from outside script opens the frame Window's realm once
//! (`PageState::WithFrameTurn`).
use super::*;
use interaction::embedder::frame::InteractionFrameId;

/// DOM mutation, animation and interaction output routing.
impl PageState {
    // cpp: browser/browser.cc:947-981
    pub(super) fn TryApplyDOMMutation(
        &self,
        m: &dom::dom_mutation::DOMMutation,
        dispatch_image: &mut dyn FnMut(u64, bool),
    ) -> Result<(), dom::dom_mutation::DOMMutationError> {
        self.TryApplyDOMMutationInTurn(m, dispatch_image, None)
    }
    /// `TryApplyDOMMutation` from a script turn: the turn is lent to the
    /// DOM for the removal's synchronous focus step (container_node.cc:982,
    /// document.cc:5788-5822), so blur and focusout reach its listeners.
    pub(super) fn TryApplyDOMMutationInTurn(
        &self,
        m: &dom::dom_mutation::DOMMutation,
        dispatch_image: &mut dyn FnMut(u64, bool),
        turn: Option<&mut dyn dom::node_removal_observer::MutationFocusTurn>,
    ) -> Result<(), dom::dom_mutation::DOMMutationError> {
        if self.ApplyPopupMutationWithoutScript(m)? {
            self.DrainPopupLifecycleWithoutScript();
            return Ok(());
        }
        let mut mutation_trace = browser_tracing::span("dom", "Page.ApplyDOMMutation");
        mutation_trace.set("mutation_type", m.mutation_type as u8 as f64);
        mutation_trace.set("node_id", m.target_node_id as f64);
        let result = {
            let _trace = browser_tracing::span("dom", "Page.DocumentApplyDOMMutation");
            self.MainDocument().document.ApplyDOMMutationInTurn(m, turn)
        };
        {
            let _trace = browser_tracing::span("dom", "Page.ProcessRenderBlockingMutations");
            self.MainDocument().connected_resources.ProcessRenderBlockingMutations();
        }
        // Canonical CharacterData/Element removal supplements run even when
        // a throwing compound mutation already changed part of the DOM.
        let effect = result?;
        {
            let _trace = browser_tracing::span("dom", "Page.DrainAttributeLifecycle");
            dom::attribute_lifecycle::DrainAttributeLifecycle(&self.MainDocument().document.Handle());
        }
        self.ApplyInvalidation(effect.invalidation);
        self.DrainPopupLifecycleWithoutScript();
        // A changed image request cancels its queued event, even if src later
        // changes back to the same URL before the event task runs.
        for request in &effect.resource {
            let Some(resources) = self.MainDocument().resources.borrow().as_ref().cloned() else {
                continue;
            };
            if let ResourceRequest::LoadDeferredImage { node_id } = request {
                resources.LoadDeferredHTMLImage(*node_id);
                continue;
            }
            let node_id = match request {
                ResourceRequest::ResetImage { node_id }
                | ResourceRequest::ImageReferrerPolicyChanged { node_id, .. } => *node_id,
                _ => continue,
            };
            let Some(index) = ({ self.MainDocument().document.borrow().GetDocument().FindNodeById(node_id) })
            else {
                continue;
            };
            if let ResourceRequest::ImageReferrerPolicyChanged { previous, .. } = request {
                if !resources.ImageReferrerPolicyChangeRequiresUpdate(index, previous.as_deref()) {
                    continue;
                }
            }
            self.MainDocument().CancelImageEvent(node_id);
            resources
                .UpdateHTMLImageLoader(
                    index,
                    dom::persistent_document::ImageLoaderUpdate::IgnorePreviousError,
                    false,
                )
                .expect("image attribute update");
        }
        let Some(connected) = effect
            .resource
            .into_iter()
            .find_map(|request| match request {
                ResourceRequest::DiscoverConnectedSubtree(request) => Some(request),
                ResourceRequest::ResetImage { .. }
                | ResourceRequest::ImageReferrerPolicyChanged { .. }
                | ResourceRequest::LoadDeferredImage { .. } => None,
            })
        else {
            return Ok(());
        };
        let node = self
            .MainDocument().document
            .borrow()
            .GetDocument()
            .FindNodeById(connected.root_node_id);
        if let Some(i) = node {
            // Attribute parsing belongs to this element. Descendant style
            // resource discovery still runs through the invalidated StyleState;
            // only insertion/content replacement prepares a connected subtree.
            let result = if m.mutation_type == DOMMutationType::kSetAttribute {
                // HTMLImageElement::ParseAttribute only updates the image
                // request for source/request attributes. Styling an already
                // loaded image must not post another load event.
                self.MainDocument().connected_resources.PrepareNode(
                    i,
                    connected.prepare_scripts,
                    connected.image_request,
                    dispatch_image,
                )
            } else {
                self.MainDocument().connected_resources.PrepareSubtree(
                    i,
                    connected.prepare_scripts,
                    dispatch_image,
                )
            };
            let resource_effects = result.unwrap_or_else(|e| std::panic::panic_any(e));
            if resource_effects.style_sheet_changed {
                self.InvalidateStylePreservingGeometry();
            }
        }
        // Preparation invalidates newly parsed sheets itself. Image completion
        // registers a later DOM task; its listener writes use this same path.
        Ok(())
    }

    pub(super) fn ApplyDOMMutation(
        &self,
        m: &dom::dom_mutation::DOMMutation,
        dispatch_image: &mut dyn FnMut(u64, bool),
    ) {
        self.TryApplyDOMMutation(m, dispatch_image)
            .unwrap_or_else(|error| std::panic::panic_any(error));
    }

    pub(super) fn ApplyAnimationOutput(&self, output: animation::AnimationOutput) {
        for mutation in output.document {
            let effects = self.MainDocument().document.ApplyAnimationMutation(mutation);
            self.ApplyInvalidation(effects.invalidation);
        }
        // LocalFrameView::SetNeedsUpdateDeferredPaintProperties /
        // ExecuteAllPendingUpdates (local_frame_view.cc): the deferred
        // transform/opacity property updates are scheduled on, or cancelled
        // from, Paint's own pending set when the animation output arrives.
        for mutation in output.paint {
            let mutation = match mutation {
                animation::PaintMutation::SetTargetedProperties { node_ids } => {
                    paint::PaintMutation::ScheduleDeferredPropertyUpdates { node_ids }
                }
                animation::PaintMutation::Commit => paint::PaintMutation::CancelDeferredPropertyUpdates,
            };
            let invalidation = self.ApplyPaintMutation(mutation);
            self.ApplyInvalidation(invalidation);
        }
        for effect in output.effects {
            match effect {
                animation::AnimationEffect::RequestBeginFrame => {
                    self.ApplyInvalidation(foundation::LifecycleInvalidation::ANIMATION_FRAME)
                }
            }
        }
    }
    pub(super) fn ApplyAnimationMutation(&self, mutation: animation::AnimationMutation) {
        let begin_frame_sample =
            matches!(&mutation, animation::AnimationMutation::BeginFrame { .. });
        let output = self
            .MainDocument().animation_engine
            .borrow_mut()
            .ApplyMutation(mutation)
            .unwrap_or_else(|_| {
                dom::error::invalid_argument("animation time must be finite and frame ordered")
            });
        if begin_frame_sample {
            let mut trace = browser_tracing::span("animation", "Animation.SampleCSSAnimations");
            trace.set("document_mutations", output.document.len() as f64);
            trace.set("paint_mutations", output.paint.len() as f64);
            trace.set("requested_begin_frame", output.effects.len() as f64);
            if browser_tracing::enabled() {
                let current_main = self.MainDocument();
                let compositor_driven = current_main.compositor_driven_animations.borrow();
                for mutation in &output.document {
                    if let animation::DocumentMutation::ApplyStyleBatch(samples) = mutation {
                        for sample in samples {
                            trace.set("sample_node_id", sample.node_id as f64);
                            trace.set("sample_effect_id", sample.effect_id as f64);
                            trace.set("sample_declarations", sample.declarations.len() as f64);
                            trace.set(
                                "sample_compositor_transform",
                                compositor_driven.keys().any(|(key, property)| {
                                    key.node_id == sample.node_id
                                        && property.0
                                            == paint::artifact::CompositedAnimationProperty::Transform
                                }) as u8 as f64,
                            );
                            trace.set(
                                "sample_compositor_opacity",
                                compositor_driven.keys().any(|(key, property)| {
                                    key.node_id == sample.node_id
                                        && property.0
                                            == paint::artifact::CompositedAnimationProperty::Opacity
                                }) as u8 as f64,
                            );
                            for declaration in &sample.declarations {
                                if declaration.property == "opacity" {
                                    if let Ok(value) = declaration.value.parse::<f64>() {
                                        trace.set("sample_opacity", value);
                                    }
                                } else if declaration.property == "transform" {
                                    let number = declaration
                                        .value
                                        .split(|character: char| {
                                            !(character.is_ascii_digit()
                                                || matches!(character, '.' | '-' | '+' | 'e' | 'E'))
                                        })
                                        .find_map(|value| value.parse::<f64>().ok());
                                    if let Some(value) = number {
                                        trace.set("sample_transform_first_number", value);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        self.ApplyAnimationOutput(output);
    }
    /// The Page's one InteractionOutput sink (`InteractionEngine::new`):
    /// every frame's outputs, applied the same way for every frame.
    pub(super) fn ApplyInteractionOutput(
        &self,
        frame: InteractionFrameId,
        output: ::interaction::output::InteractionOutput,
    ) {
        use ::interaction::output::{InteractionEffect as E, InteractionOutput as O};
        let tree = self.FrameTree().clone();
        let Some(local) = tree.FrameOrMain(frame) else {
            return;
        };
        let Some(doc) = local.CurrentDocument() else {
            return;
        };
        match output {
            // The frame's DOM mutation through its resource clients
            // (ImageLoader, connected-subtree discovery, render blocking).
            O::DocumentMutation(mutation) => {
                script_runner::local_dom_window::DOMWindowFrame::ApplyDOMMutation(
                    &*local, &mutation, None,
                )
                .unwrap_or_else(|error| std::panic::panic_any(error));
            }
            // Document::SetFocusedElement / SetHoverElement /
            // SetActiveElement: the Document records selector and paint
            // invalidation; the geometry stays a stale-paint candidate.
            O::StateMutation(mutation) => {
                let invalidation = {
                    let layout = doc.layout.borrow();
                    doc.document.borrow_mut().SetUserInteractionState(
                        &mut doc.interaction_state.borrow_mut(),
                        mutation.state,
                        &|id| layout.Query().HasEffectiveAppearance(id),
                    )
                };
                if !invalidation.is_empty() {
                    if let Some(window) = local.DomWindow() {
                        if let Ok(mut bindings) = window.web_api.DOMBindings().try_borrow_mut() {
                            bindings
                                .SetFocusedNode(mutation.state.focused_element.map(dom::Element::Id));
                        }
                    }
                }
                local.ApplyInvalidation(invalidation);
            }
            O::Effect(E::MouseClickActivation { target_node_id }) => {
                let document = doc.document.borrow().GetDocument().RootHandle().Identity();
                self.view_client
                    .borrow_mut()
                    .DidDispatchClick(document, target_node_id);
            }
            // CloseWatcherManager::HandleCloseRequest of the frame, in the
            // frame Window's realm.
            O::Effect(E::SignalCloseWatchers) => {
                self.WithFrameTurn(frame, |engine, document, script| {
                    let Some(delegate) = engine.Frame(&frame) else {
                        return;
                    };
                    let result = match script {
                        Some(script) => delegate.WithScriptInvocation(script).SignalCloseWatchers(document),
                        None => delegate.SignalCloseWatchers(document),
                    };
                    result.unwrap_or_else(|error| std::panic::panic_any(error))
                });
            }
            O::Effect(E::NotifyHistoryUserActivation(now)) => {
                self.interaction_engine
                    .EventHandling()
                    .Page()
                    .NotifyHistoryUserActivation(frame, now);
            }
            O::Effect(E::ConsumeHistoryUserActivation) => {
                self.interaction_engine
                    .EventHandling()
                    .Page()
                    .ConsumeHistoryUserActivation(frame);
            }
            // FrameSelection's selectionchange task on the frame's Document
            // (Document::EnqueueSelectionchangeEvent).
            O::Effect(E::ScheduleSelectionchange { target }) => {
                doc.QueueSelectionchangeEvent(target);
            }
            // ChromeClientImpl::FocusedElementChanged → the local root's
            // WebLocalFrameClient (chrome_client_impl.cc; the host hears the
            // local root's focus only).
            O::Effect(E::FocusedElementChanged {
                old,
                new,
                focus_type,
            }) => {
                if local.IsLocalRoot() {
                    local
                        .WebClient()
                        .borrow_mut()
                        .DidChangeFocusedElement(old, new, focus_type);
                }
            }
            // EventHandler::CaptureMouseEventsToWidget → the frame's
            // LocalFrameClient::SetMouseCapture.
            O::Effect(E::CaptureMouseEventsToWidget(capture)) => {
                local.WebClient().borrow_mut().CaptureMouseEventsToWidget(capture);
            }
            // FormSubmission::Navigate (form_submission.cc): the request is
            // built against the form's Document and routed to its target.
            O::Effect(E::SubmitForm {
                parameters,
                entries,
            }) => {
                let base = doc
                    .document
                    .borrow()
                    .GetDocument()
                    .BaseURL()
                    .AsStr()
                    .to_owned();
                match crate::form_submission::BuildRequest(&base, &parameters, &entries) {
                    Ok(Some(request)) => {
                        tree.RouteTargetNavigation(frame, request, parameters.scheduling.clone())
                    }
                    Err(error) => local.WebClient().borrow_mut().DidFail(&error.to_string()),
                    Ok(None) => {}
                }
            }
            O::Effect(E::FormSubmissionError(error)) => {
                // Removal/document replacement during synchronous listeners
                // abandons this source transaction without navigating.
                if !matches!(
                    error,
                    interaction::output::FormDataAdmission::StaleSubmission { .. }
                ) {
                    local
                        .WebClient()
                        .borrow_mut()
                        .DidFail(&format!("form submission: {error:?}"));
                }
            }
        }
    }

    /// One turn of `frame`'s Interaction started from outside script (host
    /// input, a frame task, a BeginFrame step): the frame Window's realm is
    /// entered once and its ScriptState lent as the turn's script
    /// (LocalDOMWindow::RunInteractionTurn), followed by the Window's
    /// task-end checkpoint. A frame whose Document has no Window runs the
    /// turn with no author listener. None when the frame has no Interaction.
    pub(super) fn WithFrameTurn<R>(
        &self,
        frame: InteractionFrameId,
        run: impl FnOnce(
            &interaction::InteractionEngine,
            &interaction::mutation::InteractionDocument,
            Option<&dyn interaction::mutation::ScriptInvocation>,
        ) -> R,
    ) -> Option<R> {
        let local = self.FrameTree().FrameOrMain(frame)?;
        let doc = local.CurrentDocument()?;
        let document = doc.document.Handle();
        let engine = &self.interaction_engine;
        match local.DomWindow() {
            Some(window) => window
                .RunInteractionTurn(|script| run(engine, &document, Some(script)))
                .ok(),
            None => Some(run(engine, &document, None)),
        }
    }
}