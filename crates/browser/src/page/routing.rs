//! Page effect routing: DOM mutations, interaction outputs and animation outputs to their engines.
use super::*;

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
            self.main.Current().document.ApplyDOMMutationInTurn(m, turn)
        };
        {
            let _trace = browser_tracing::span("dom", "Page.ProcessRenderBlockingMutations");
            self.main.Current().connected_resources.ProcessRenderBlockingMutations();
        }
        // Canonical CharacterData/Element removal supplements run even when
        // a throwing compound mutation already changed part of the DOM.
        let effect = result?;
        {
            let _trace = browser_tracing::span("dom", "Page.DrainAttributeLifecycle");
            dom::attribute_lifecycle::DrainAttributeLifecycle(&self.main.Current().document.Handle());
        }
        self.ApplyInvalidation(effect.invalidation);
        self.DrainPopupLifecycleWithoutScript();
        // A changed image request cancels its queued event, even if src later
        // changes back to the same URL before the event task runs.
        for request in &effect.resource {
            let Some(resources) = self.main.Current().resources.borrow().as_ref().cloned() else {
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
            let Some(index) = ({ self.main.Current().document.borrow().GetDocument().FindNodeById(node_id) })
            else {
                continue;
            };
            if let ResourceRequest::ImageReferrerPolicyChanged { previous, .. } = request {
                if !resources.ImageReferrerPolicyChangeRequiresUpdate(index, previous.as_deref()) {
                    continue;
                }
            }
            self.main.Current().CancelImageEvent(node_id);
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
            .main.Current().document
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
                self.main.Current().connected_resources.PrepareNode(
                    i,
                    connected.prepare_scripts,
                    connected.image_request,
                    dispatch_image,
                )
            } else {
                self.main.Current().connected_resources.PrepareSubtree(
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
            let effects = self.main.Current().document.ApplyAnimationMutation(mutation);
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
            .main.Current().animation_engine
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
                let current_main = self.main.Current();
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
    pub(super) fn ApplyInteractionOutput(&self, output: ::interaction::output::InteractionOutput) {
        match output {
            ::interaction::output::InteractionOutput::Effect(
                ::interaction::output::InteractionEffect::MouseClickActivation { target_node_id },
            ) => {
                let document = self.main.Current().document.borrow().GetDocument().RootHandle().Identity();
                self.chrome_client
                    .borrow_mut()
                    .DidDispatchClick(document, target_node_id);
            }
            ::interaction::output::InteractionOutput::Effect(
                ::interaction::output::InteractionEffect::SignalCloseWatchers,
            ) => {
                let domain = self.FrameTree();
                domain.WithInputListeners(domain.root, |engine, document| {
                    engine
                        .SignalCloseWatchers(document)
                        .unwrap_or_else(|error| std::panic::panic_any(error))
                });
            }
            ::interaction::output::InteractionOutput::Effect(
                ::interaction::output::InteractionEffect::NotifyHistoryUserActivation(now),
            ) => {
                let domain = self.FrameTree();
                domain.NotifyHistoryUserActivation(domain.root, now);
            }
            ::interaction::output::InteractionOutput::Effect(
                ::interaction::output::InteractionEffect::ConsumeHistoryUserActivation,
            ) => {
                self.FrameTree()
                    .ConsumeHistoryUserActivation();
            }
            ::interaction::output::InteractionOutput::Effect(
                ::interaction::output::InteractionEffect::CaptureMouseEventsToWidget(capture),
            ) => {
                self.client.borrow_mut().CaptureMouseEventsToWidget(capture);
            }
            ::interaction::output::InteractionOutput::DocumentMutation(mutation) => {
                self.ApplyDOMMutationWithoutScript(&mutation);
            }
            ::interaction::output::InteractionOutput::StateMutation(mutation) => {
                self.SetUserInteractionState(mutation);
            }
            ::interaction::output::InteractionOutput::Effect(
                ::interaction::output::InteractionEffect::PrepareFormSubmission(submission),
            ) => {
                self.main.Current().pending_form_submissions
                    .borrow_mut()
                    .push_back(submission);
            }
            ::interaction::output::InteractionOutput::Effect(
                ::interaction::output::InteractionEffect::FormSubmissionError(error),
            ) => {
                // Removal/document replacement during synchronous listeners
                // abandons this source transaction without navigating.
                if !matches!(
                    error,
                    interaction::output::FormDataAdmission::StaleSubmission { .. }
                ) {
                    self.client
                        .borrow_mut()
                        .DidFail(&format!("form submission: {error:?}"));
                }
            }
            ::interaction::output::InteractionOutput::Effect(
                ::interaction::output::InteractionEffect::SubmitForm {
                    parameters,
                    entries,
                },
            ) => {
                let base = self
                    .main.Current().resources
                    .borrow()
                    .as_ref()
                    .map(|resources| resources.BaseURL())
                    .unwrap_or_default();
                match crate::form_submission::BuildRequest(&base, &parameters, &entries) {
                    Ok(Some(request)) => self.FrameTree().RouteTargetNavigation(
                        self.FrameTree().root,
                        request,
                        parameters.scheduling.clone(),
                    ),
                    Err(error) => self.client.borrow_mut().DidFail(&error.to_string()),
                    Ok(None) => {}
                }
            }
        }
    }
    /// Page owns lifecycle preparation; Interaction owns all entry decisions
    /// and synchronous formdata dispatch. Resume's Layout borrow ends before
    /// Finish can enter any author listener.
    pub(super) fn CompleteFormDataConstruction(
        &self,
        interaction: &interaction::Interaction<'_>,
        document: &interaction::mutation::InteractionDocument,
        token: interaction::output::FormSubmissionToken,
    ) -> Result<
        Rc<interaction::fileapi::FormDataObject>,
        interaction::fileapi::FormDataConstructionError,
    > {
        use interaction::{
            fileapi::FormDataConstructionError as E, output::PrepareFormEntryListResult,
        };
        if !Rc::ptr_eq(document, &self.main.Current().document.Handle()) {
            return Err(E::InvalidState("The form belongs to a different Document."));
        }
        self.EnsureLayoutOutput();
        let prepared = {
            let current_main = self.main.Current();
            let layout = current_main.layout.borrow();
            let output = layout
                .Query().Output()
                .ok_or(E::InvalidState("FormData requires current form layout."))?;
            interaction
                .ResumeFormSubmission(
                    document,
                    token,
                    interaction::embedder::editing::PreparedEditingGeometry::new(
                        output,
                    ),
                )
                .map_err(interaction::output::FormDataConstructionErrorFor)?
        };
        // The resident Layout borrow above is gone before author formdata
        // listeners run, in this same constructor binding invocation.
        match prepared {
            Some(PrepareFormEntryListResult::Ready(pending)) => {
                interaction.FinishFormData(document, pending)
            }
            Some(PrepareFormEntryListResult::NeedsLifecycle(_)) => Err(E::InvalidState(
                "FormData layout preparation did not complete.",
            )),
            None => Err(E::InvalidState("The form is constructing entry list.")),
        }
    }
    pub(super) fn CompleteFormSubmissions(
        &self,
        interaction: &interaction::Interaction<'_>,
        document: &interaction::mutation::InteractionDocument,
    ) {
        loop {
            let Some(submission) = self.main.Current().pending_form_submissions.borrow_mut().pop_front() else {
                break;
            };
            self.EnsureLayoutOutput();
            let prepared = {
                let current_main = self.main.Current();
                let layout = current_main.layout.borrow();
                layout.Query().Output().map(|output| {
                    interaction.ResumeFormSubmission(
                        document,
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
                )))) => {
                    interaction.FinishFormSubmission(document, pending, submission.parameters);
                }
                Some(Ok(None)) => {}
                Some(Err(error)) => {
                    self.ApplyInteractionOutput(interaction::output::InteractionOutput::Effect(
                        interaction::output::InteractionEffect::FormSubmissionError(error),
                    ))
                }
                Some(Ok(Some(
                    interaction::output::PrepareFormEntryListResult::NeedsLifecycle(_),
                )))
                | None => {
                    self.client
                        .borrow_mut()
                        .DidFail("form submission has no prepared layout output");
                }
            }
        }
    }
}
