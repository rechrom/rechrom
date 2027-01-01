//! A frame's effect routing: its interaction outputs and its Document's
//! animation outputs to their engines. Every frame's Interaction emits
//! through the Page's one sink (the `InteractionEngine`'s output), which
//! hands each output to the frame that produced it
//! (`LocalFrame::ApplyInteractionOutput`); a turn the embedder starts from
//! outside script opens the frame Window's realm once
//! (`LocalFrame::WithFrameTurn`).
use super::local_frame::LocalFrame;
use super::*;
use interaction::embedder::frame::InteractionFrameId;

/// The outside inputs a host door applies to one frame's own Document (the
/// Page's host doors apply them to the main frame, WebLocalFrameImpl's
/// calls on WebViewImpl::MainFrameImpl()).
impl LocalFrame {
    /// Rechrom-only, no Blink counterpart: the animation engine's targeted
    /// paint batch proves that only Element.animate() samples changed since
    /// the frame's last committed lifecycle (one BeginFrame can deliver
    /// several). Any other external input revokes that proof, so each input
    /// below except `ApplyAnimationTick` ends the batch first, as do the
    /// compositor scroll reflection and a local SVG resource change during
    /// style resolution.
    pub(super) fn EndAnimationPaintBatch(&self) {
        self.ApplyAnimationMutation(animation::AnimationMutation::InvalidatePaintBatch);
    }
    /// A DOM mutation of the frame's Document outside any script turn
    /// (no-JS Page mutations and interaction control-value actions);
    /// JavaScript DOM mutations use the Window's runtime scope
    /// (`LocalDOMWindow::ApplyDOMMutation`).
    pub(super) fn ApplyDOMMutationWithoutScript(&self, m: &dom::dom_mutation::DOMMutation) {
        self.EndAnimationPaintBatch();
        script_runner::local_dom_window::DOMWindowFrame::ApplyDOMMutation(self, m, None)
            .unwrap_or_else(|error| std::panic::panic_any(error));
    }
    /// Document::SetFocusedElement / SetHoverElement / SetActiveElement of
    /// the frame's current Document.
    pub(super) fn ApplyUserInteractionState(&self, m: dom::InteractionStateMutation) {
        self.EndAnimationPaintBatch();
        if let Some(doc) = self.CurrentDocument() {
            self.SetUserInteractionState(&doc, m);
        }
    }
    /// A parsed sheet added to the frame's Document
    /// (Document.adoptedStyleSheets).
    pub(super) fn AddParsedStyleSheet(&self, m: document_resources::CSSOMMutation) {
        self.EndAnimationPaintBatch();
        let Some(resources) = self.CurrentDocument().and_then(|doc| doc.Resources()) else {
            panic!("stylesheet before navigation");
        };
        let invalidation = resources
            .AddParsedStyleSheet(m.style_sheet, &m.base_url)
            .unwrap_or_else(|e| std::panic::panic_any(e));
        self.ApplyInvalidation(invalidation);
    }
    /// ScrollableArea::SetScrollOffset (core/scroll/scrollable_area.cc) in
    /// the frame's Document: the resident PaintLayerScrollableArea, the
    /// offset's only owner, takes the offset now, so the caller's next read
    /// sees it; the Document enqueues the scroll event and keeps the
    /// paint-property update for the next lifecycle.
    pub(super) fn SetScrollOffset(&self, m: document::ScrollMutation) {
        self.EndAnimationPaintBatch();
        let Some(doc) = self.CurrentDocument() else {
            return;
        };
        let invalidation = doc.SetScrollOffset(m);
        self.ApplyInvalidation(invalidation);
    }
    /// One animation-clock tick of the frame Document's AnimationEngine.
    pub(super) fn ApplyAnimationTick(&self, m: animation::AnimationTick) {
        self.ApplyAnimationMutation(animation::AnimationMutation::Tick(m));
    }
    /// A Page-wide style input (preferred color scheme, forced colors,
    /// device scale) restyles the frame's Document and rewalks its resource
    /// references at the next resource pass (Rechrom: the Document's style
    /// image and sheet references follow the new computed styles).
    pub(super) fn InvalidateStyle(&self) {
        if let Some(doc) = self.CurrentDocument() {
            {
                let owner = doc.engines.document.borrow();
                let lifecycle = owner.GetDocument().Lifecycle();
                lifecycle.ScheduleLayout();
                lifecycle.ScheduleVisualUpdate();
            }
            doc.MarkResourceReferencesDirty(ResourceReferenceDirty::ALL);
        }
        self.ScheduleAnimation();
    }
    /// LocalFrameView::SetNeedsPaintPropertyUpdate / InvalidatePaint of the
    /// frame's view (a base background or retained-raster change): the
    /// frame's Document repaints at its next lifecycle.
    pub(super) fn InvalidatePaint(&self) {
        if let Some(doc) = self.CurrentDocument() {
            doc.engines.document.borrow_mut().InvalidatePaint();
        }
    }
    /// A text-measurement input changed (FontCache::Invalidate, device
    /// scale or layout zoom): the frame Document's layout geometry is no
    /// longer current, while its DOM-to-LayoutObject attachment stays.
    pub(super) fn InvalidateLayoutGeometry(&self) {
        if let Some(doc) = self.CurrentDocument() {
            doc.engines.document.borrow_mut().InvalidateLayoutGeometry();
        }
    }
}

/// A frame's animation and interaction output routing, the same for the
/// main frame and every child frame.
impl LocalFrame {
    /// The frame Document's AnimationEngine output: style samples on the
    /// Document, deferred property updates on the local root's Paint and a
    /// BeginFrame request through the frame.
    pub(super) fn ApplyAnimationOutput(&self, output: animation::AnimationOutput) {
        let (Some(page), Some(doc)) = (self.Page(), self.CurrentDocument()) else {
            return;
        };
        for mutation in output.document {
            let effects = doc.engines.document.ApplyAnimationMutation(mutation);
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
            let invalidation = page.ApplyPaintMutation(mutation);
            self.ApplyInvalidation(invalidation);
        }
        for effect in output.effects {
            match effect {
                animation::AnimationEffect::RequestBeginFrame => {
                    self.ApplyInvalidation(foundation::LifecycleInvalidation::ANIMATION_FRAME)
                }
            }
        }
        // CSS transition / animation events (Document::
        // EnqueueAnimationFrameEvent).
        if animation::CSS_ANIMATIONS_ENABLED && !output.events.is_empty() {
            let invalidation = doc.engines.document.EnqueueCSSAnimationEvents(output.events);
            self.ApplyInvalidation(invalidation);
        }
    }
    /// DocumentAnimations of the frame's Document: one AnimationEngine
    /// mutation and its output.
    pub(super) fn ApplyAnimationMutation(&self, mutation: animation::AnimationMutation) {
        let Some(doc) = self.CurrentDocument() else {
            return;
        };
        let begin_frame_sample =
            matches!(&mutation, animation::AnimationMutation::BeginFrame { .. });
        let output = doc
            .engines.animation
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
                use animation::compositor_animations::CompositorTargetProperty;
                let animations = doc.engines.animation.borrow();
                for mutation in &output.document {
                    if let animation::DocumentMutation::ApplyStyleBatch(samples) = mutation {
                        for sample in samples {
                            trace.set("sample_node_id", sample.node_id as f64);
                            trace.set("sample_effect_id", sample.effect_id as f64);
                            trace.set("sample_declarations", sample.declarations.len() as f64);
                            trace.set(
                                "sample_compositor_transform",
                                animations.HasCompositorAnimation(
                                    sample.node_id, CompositorTargetProperty::Transform,
                                ) as u8 as f64,
                            );
                            trace.set(
                                "sample_compositor_opacity",
                                animations.HasCompositorAnimation(
                                    sample.node_id, CompositorTargetProperty::Opacity,
                                ) as u8 as f64,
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
    /// The frame's InteractionOutput, which the Page's one sink
    /// (`InteractionEngine::SetOutput`) hands to the frame that produced it.
    pub(super) fn ApplyInteractionOutput(
        self: &Rc<Self>,
        output: ::interaction::output::InteractionOutput,
    ) {
        use ::interaction::output::{InteractionEffect as E, InteractionOutput as O};
        let (Some(page), Some(tree)) = (self.Page(), self.Tree()) else {
            return;
        };
        let frame: InteractionFrameId = self.state.Identity();
        let local = self;
        let Some(doc) = local.CurrentDocument() else {
            return;
        };
        match output {
            O::Fragment(mutation) => document_fragments::DocumentFragmentEngine
                .Apply(doc.engines.document.Cell(), mutation),
            O::DocumentState { owner, mutation } => {
                // A callback may have navigated while keeping the same frame token.
                if std::ptr::eq(owner, doc.engines.document.Cell()) {
                    owner.borrow_mut().ApplyInteraction(mutation);
                }
            }
            O::FrameMutation(mutation) => local.ApplyFrameMutation(&doc, mutation),
            // The frame's DOM mutation through its resource clients
            // (ImageLoader, connected-subtree discovery, render blocking).
            O::DocumentMutation(mutation) => {
                script_runner::local_dom_window::DOMWindowFrame::ApplyDOMMutation(
                    &**local, mutation, None,
                )
                .unwrap_or_else(|error| std::panic::panic_any(error));
            }
            // Document::SetFocusedElement / SetHoverElement /
            // SetActiveElement: the Document records selector and paint
            // invalidation; the geometry stays a stale-paint candidate.
            O::StateMutation(mutation) => {
                let invalidation = {
                    let layout = doc.Layout().borrow();
                    doc.engines.document.borrow_mut().SetUserInteractionState(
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
            O::Effect(E::SetTapHighlight(target)) => page.SetTapHighlight(target),
            O::Effect(E::FadeTapHighlight) => page.FadeTapHighlight(),
            O::Effect(E::MouseClickActivation { target_node_id }) => {
                let document = doc.engines.document.borrow().GetDocument().RootHandle().Identity();
                page.view_client
                    .borrow_mut()
                    .DidDispatchClick(document, target_node_id);
            }
            // CloseWatcherManager::HandleCloseRequest of the frame, in the
            // frame Window's realm.
            O::Effect(E::SignalCloseWatchers) => {
                self.WithFrameTurn(|engine, document, script| {
                    engine.ApplyInTurn(
                        frame,
                        interaction::mutation::InteractionMutation::SignalCloseWatchers,
                        interaction::mutation::TurnScope::Document(document).WithScript(script),
                    ).unwrap_or_else(|error| std::panic::panic_any(error))
                });
            }
            // LayoutShiftTracker::NotifyInput's release of the pointerdown
            // buffer: the frame's LocalFrameView reports the buffered shift.
            O::Effect(E::ReportBufferedLayoutShift) => {
                let start_time = page.CompositorClock().InputTime(std::time::Instant::now());
                doc.ReportBufferedLayoutShift(start_time);
            }
            O::Effect(E::NotifyHistoryUserActivation(now)) => {
                page.ApplyPageInteraction(interaction::mutation::PageInteractionMutation::NotifyHistoryUserActivation(frame, now));
            }
            O::Effect(E::ConsumeHistoryUserActivation) => {
                page.ApplyPageInteraction(interaction::mutation::PageInteractionMutation::ConsumeHistoryUserActivation(frame));
            }
            // FrameSelection's selectionchange task on the frame's Document
            // (Document::EnqueueSelectionchangeEvent).
            O::Effect(E::ScheduleSelectionchange { target }) => {
                doc.QueueSelectionchangeEvent(target);
            }
            // Element::Focus (element.cc:8524-8533) and WidgetBase::
            // ShowVirtualKeyboardOnElementFocus (widget_base.cc:1400-1412).
            O::Effect(E::ShowVirtualKeyboardOnElementFocus) => {
                if local.IsLocalRoot()
                    && doc.Interaction().is_some_and(|i| i.Query().HasStickyUserActivation())
                {
                    page.widget.ShowVirtualKeyboard();
                }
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
                // FormSubmission::Create, form_submission.cc:272-275. Only
                // non-empty actions resolve against the saved base URL.
                let document_url = doc.engines
                    .document
                    .borrow()
                    .GetDocument()
                    .DocumentURL()
                    .to_owned();
                match crate::form_submission::BuildRequest(&document_url, &parameters, &entries) {
                    Ok(Some(request)) => {
                        tree.RouteTargetNavigation(
                            frame,
                            request,
                            parameters.scheduling.clone(),
                            parameters.replace_history_if_self,
                        )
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
        run: impl FnOnce(
            &dyn interaction::embedder::IInteractionEngine,
            &interaction::mutation::InteractionDocument,
            Option<&dyn interaction::mutation::ScriptInvocation>,
        ) -> R,
    ) -> Option<R> {
        let page = self.Page()?;
        let doc = self.CurrentDocument()?;
        let document = doc.engines.document.Handle();
        let engine = page.InteractionEngine()?;
        match self.DomWindow() {
            Some(window) => window
                .RunInteractionTurn(|script| run(engine, &document, Some(script)))
                .ok(),
            None => Some(run(engine, &document, None)),
        }
    }
}
