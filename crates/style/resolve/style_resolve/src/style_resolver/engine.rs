// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink StyleResolver::ResolveStyle (style_resolver.cc:1378-1505).
//! Keep request validation and font use common to all selected engines.
//! The caller adjusts the returned builder, then takes its style once.
use super::*;
pub use crate::style_cascade::engine::StyleValueRequest;
use style_parser::css_value::CSSValuePayload;

pub type StyleResolution = BaseStyleOutput<ComputedStyleBuilder>;
pub type StyleResolutionResult = Result<StyleResolution, Vec<StyleResolutionFailure>>;

/// One selected service handles ordinary elements, highlights, generated
/// pseudos, overscroll parents and uncached scrollbar parts. Return the
/// dependency facts together with the builder or reject the whole request.
// Kept: StyleResolver::ResolveStyle embedder service, default impl in style_resolve.
pub trait IStyleResolverEngine {
    fn ResolveStyle(&self, request: StyleResolveRequest<'_>) -> StyleResolutionResult;

    /// Resolve the LayoutView style after element updates and on clean
    /// passes. The document owns the commit and Layout notification.
    fn ResolveViewportStyle(&self, request: ViewportStyleRequest<'_>) -> ComputedStyleHandle;

    /// StyleResolver::ComputeValue on a clone, without matching or publication.
    fn ComputeValue(&self, request: StyleValueRequest<'_, '_>) -> Result<(), CascadeFallback>;

    /// Release only this document. Other frames can share this instance.
    fn DidDetach(&self, _document: dom::Node) {}
}

/// A single-use request. The document's rule sets, selector sessions and
/// cascade collaborators stay private even when a caller delegates a request.
pub struct StyleResolveRequest<'a> {
    inputs: BaseStyleInputs<'a>,
    matching: &'a dyn IStyleRuleMatchingEngine,
    document_state: Option<&'a DocumentResolverState>,
}

impl StyleResolveRequest<'_> {
    pub fn GetDocument(&self) -> &Document {
        self.inputs.matching.document
    }

    pub fn GetElement(&self) -> dom::Element {
        self.GetDocument()
            .ElementHandle(self.inputs.matching.element_index)
            .expect("validated style target")
    }

    pub fn PseudoId(&self) -> PseudoId {
        self.inputs.collaborators.pseudo_id
    }

    pub fn PseudoArgument(&self) -> Option<&AtomicString> {
        self.inputs.collaborators.pseudo_argument.as_ref()
    }

    pub fn ParentStyle(&self) -> Option<&ComputedStyle> {
        self.inputs.parent.as_ref().map(StyleRef)
    }

    pub fn OriginatingStyle(&self) -> Option<&ComputedStyle> {
        self.inputs
            .collaborators
            .originating_style
            .as_ref()
            .map(StyleRef)
    }

    pub fn IsEnsuringStyle(&self) -> bool {
        self.inputs.collaborators.is_ensuring_style
    }

    pub fn Media(&self) -> &MediaValuesCachedData {
        self.inputs.matching.media
    }

    /// Start a replacement result with initial values and inherited properties.
    /// No rules are matched. Supply the facts for any additional dependencies,
    /// including pseudo matches. Leave variable_dependencies_complete false
    /// unless this implementation can prove the dependency sets are complete.
    pub fn InheritedStyle(&self) -> StyleResolution {
        let inputs = &self.inputs.collaborators;
        let initial = InitialStyleForDocument(self.Media(), inputs.color_scheme_settings);
        let mut style = match self.ParentStyle() {
            Some(parent) => ComputedStyleBuilder::from_initial_and_parent(
                StyleRef(&initial),
                parent,
                IsAtShadowBoundary::kNotAtShadowBoundary,
            ),
            None => ComputedStyleBuilder::from_style(StyleRef(&initial)),
        };
        style.SetStyleType(inputs.pseudo_id);
        StyleResolution {
            style,
            custom_properties: Rc::new(
                inputs.parent_custom_properties.cloned().unwrap_or_default(),
            ),
            matched_signatures: Vec::new(),
            referenced_custom_properties: Default::default(),
            local_custom_properties: Default::default(),
            variable_dependencies_complete: false,
            metrics: BaseStyleMetrics {
                had_no_matched_properties: true,
                ..Default::default()
            },
        }
    }
}

impl DocumentResolverState {
    /// All five document entry points lend the same state for this call.
    pub fn Resolve<'a>(
        &'a self,
        inputs: BaseStyleInputs<'a>,
        engine: &dyn IStyleResolverEngine,
        matching: &'a dyn IStyleRuleMatchingEngine,
    ) -> StyleResolutionResult {
        inputs.Dispatch(engine, matching, Some(self))
    }
}

impl<'a> BaseStyleInputs<'a> {
    /// Standalone resolution uses the collaborators supplied by the caller.
    pub fn Resolve(
        self,
        engine: &dyn IStyleResolverEngine,
        matching: &'a dyn IStyleRuleMatchingEngine,
    ) -> StyleResolutionResult {
        self.Dispatch(engine, matching, None)
    }

    /// Validate live owners before dispatch, including for a custom engine.
    /// Only a successful resolution may announce the selected font.
    fn Dispatch(
        self,
        engine: &dyn IStyleResolverEngine,
        matching: &'a dyn IStyleRuleMatchingEngine,
        document_state: Option<&'a DocumentResolverState>,
    ) -> StyleResolutionResult {
        let document = self.matching.document;
        let element = self.matching.element_index;
        let collaborators = &self.collaborators;
        if element >= document.NodeCount() || document.Node(element).Type() != DOMNodeType::kElement
        {
            return Err(vec![StyleResolutionFailure::Unsupported(
                "non-element-style-target",
            )]);
        }
        let node = document.Node(element);
        if self.parent.is_none()
            && !collaborators.is_document_element
            && !IsHighlightPseudoElement(collaborators.pseudo_id)
        {
            return Err(vec![StyleResolutionFailure::Unsupported(
                "base:missing-parent-owner",
            )]);
        }
        // DOM animation samples must first be parsed into the same typed
        // interpolation owner StyleCascadeInputs uses. Refuse an incomplete
        // bundle rather than resolving a non-animated base and publishing it
        // as the final result.
        if collaborators.pseudo_id == PseudoId::kPseudoIdNone
            && ((!document.AnimationStyles(node.Id()).is_empty()
                && collaborators.animations.is_none())
                || (!document.TransitionStyles(node.Id()).is_empty()
                    && collaborators.transitions.is_none()))
        {
            return Err(vec![StyleResolutionFailure::Unsupported(
                "base:missing-interpolation-owner",
            )]);
        }
        if IsHighlightPseudoElement(collaborators.pseudo_id)
            && collaborators.originating_style.is_none()
        {
            return Err(vec![StyleResolutionFailure::Unsupported(
                "base:missing-highlight-originating-style",
            )]);
        }
        let fonts = collaborators.font_metrics;
        let output = engine.ResolveStyle(StyleResolveRequest {
            inputs: self,
            matching,
            document_state,
        })?;
        if let Some(fonts) = fonts {
            fonts.WillUseFont(output.style.GetFontDescription());
        }
        Ok(output)
    }
}

pub struct StyleResolverEngine {
    cascade: Box<dyn IStyleCascadeEngine>,
    adjuster: Box<dyn IStyleAdjusterEngine>,
}

impl StyleResolverEngine {
    pub fn new(
        cascade: Box<dyn IStyleCascadeEngine>,
        adjuster: Box<dyn IStyleAdjusterEngine>,
    ) -> Self {
        Self { cascade, adjuster }
    }

    pub(super) fn ForElement<'d>(
        &self,
        matching: &'d dyn IStyleRuleMatchingEngine,
        inputs: RuleMatchingInputs<'d>,
        collaborators: StyleResolverInputs<'d>,
    ) -> StyleResolver<'d, '_> {
        StyleResolver::with_engines(
            inputs,
            collaborators,
            matching,
            self.cascade.as_ref(),
            self.adjuster.as_ref(),
        )
    }
}

impl Default for StyleResolverEngine {
    fn default() -> Self {
        Self::new(
            Box::new(StyleCascadeEngine),
            Box::new(StyleAdjusterEngine::default()),
        )
    }
}

impl IStyleResolverEngine for StyleResolverEngine {
    fn ResolveViewportStyle(&self, request: ViewportStyleRequest<'_>) -> ComputedStyleHandle {
        request.Propagate()
    }

    fn ResolveStyle(&self, request: StyleResolveRequest<'_>) -> StyleResolutionResult {
        let BaseStyleInputs {
            matching: inputs,
            parent,
            mut collaborators,
        } = request.inputs;
        let document = inputs.document;
        let element = inputs.element_index;
        let mut trace = browser_tracing::span("style_resolve", "StyleResolver.ResolveElement");
        trace.set("node_id", document.Node(element).Id() as f64);
        trace.set("pseudo", collaborators.pseudo_id.value() as f64);
        trace.set(
            "parent_custom_properties",
            collaborators
                .parent_custom_properties
                .map_or(0, |p| p.values.len()) as f64,
        );
        // cpp: StyleResolver::ApplyBaseStyleNoCache supports a StyleRequest
        // for an originating element. Before/after use the virtual-pseudo
        // path, while first-letter uses the source dynamic-pseudo result
        // because CSSLogicalCombinationPseudo is disabled at the pinned
        // Chromium commit. Placeholder is matched against its retained
        // UA-shadow element while the outer request retains the
        // originating-element owner.
        if collaborators.pseudo_id != PseudoId::kPseudoIdNone
            && !StyleResolver::SupportsPseudoStyle(collaborators.pseudo_id)
        {
            return Err(vec![StyleResolutionFailure::Unsupported(
                "base:unsupported-pseudo-request",
            )]);
        }
        // The resolution is element-specific, so the cascade subject is not
        // an additional document lookup. Callers may still override it for
        // the originating element of a pseudo request.
        collaborators.subject_node.get_or_insert(element);
        let setup_trace =
            browser_tracing::span("style_resolve", "StyleResolver.ResolveElementSetup");
        if let Some(state) = request.document_state {
            state.Bind(document, &mut collaborators);
        }
        let resolver = self.ForElement(request.matching, inputs, collaborators);
        let request = resolver.NewStyleRequest();
        drop(setup_trace);
        let context = {
            // The nearest-size-container ancestor walk (style_recalc_context.cc:15-64).
            let _trace =
                browser_tracing::span("style_resolve", "StyleResolver.NewStyleRecalcContext");
            resolver.NewStyleRecalcContext()
        };
        let state_trace = browser_tracing::span("style_resolve", "StyleResolver.NewResolverState");
        let mut state = resolver.NewStyleResolverState(element, &request);
        state.parent = parent.map(Rc::new);
        state.layout_parent = state.parent.clone();
        state.originating_style = resolver
            .collaborators
            .originating_style
            .clone()
            .map(Rc::new);
        let mut cascade = ElementCascade::default();
        drop(state_trace);
        resolver.ResolveStyle(element, &context, &request, &mut state, &mut cascade);
        drop(cascade);
        let _finish_trace =
            browser_tracing::span("style_resolve", "StyleResolver.ResolveElementFinish");
        // cpp: style_resolver.cc:1408-1412 and StyleResolverState::TakeStyle
        // (style_resolver_state.cc:179-196): a kForRenderer pseudo request
        // that matched no properties yields no style; the builder is still
        // returned, so the caller reads HadNoMatchedProperties from the
        // metrics.
        let had_no_matched_properties = state.had_no_matched_properties;
        let style: ComputedStyleBuilder = state.builder;
        {
            let metrics = resolver.base_style_metrics.borrow();
            trace.set(
                "incremental_style_updates",
                metrics.incremental_style_updates as f64,
            );
            trace.set("cache_hits", metrics.matched_property_cache_hits as f64);
            trace.set("cache_adds", metrics.matched_property_cache_adds as f64);
            trace.set("collector_calls", metrics.collector_calls as f64);
            trace.set(
                "candidates_considered",
                metrics.candidates_considered as f64,
            );
        }
        let failures = resolver.take_failures();
        trace.set("failures", failures.len() as f64);
        if !failures.is_empty() {
            return Err(failures);
        }
        let custom_properties = resolver
            .cascade_custom_output
            .borrow_mut()
            .take()
            .ok_or_else(|| {
                vec![StyleResolutionFailure::Unsupported(
                    "base:missing-custom-properties-output",
                )]
            })?;
        let matched_signatures = std::mem::take(&mut *resolver.matched_signatures.borrow_mut());
        let mut metrics = resolver.base_style_metrics.borrow().clone();
        metrics.had_no_matched_properties = had_no_matched_properties;
        let variable_dependencies_complete = resolver.variable_dependencies_complete.get();
        let referenced_custom_properties =
            std::mem::take(&mut *resolver.referenced_custom_properties.borrow_mut());
        let local_custom_properties =
            std::mem::take(&mut *resolver.local_custom_properties.borrow_mut());
        Ok(BaseStyleOutput {
            style,
            custom_properties,
            matched_signatures,
            referenced_custom_properties,
            local_custom_properties,
            variable_dependencies_complete,
            metrics,
        })
    }

    // cpp: style_resolver.cc:3020-3086. Use the existing substitution
    // environment, then apply exactly one author declaration to the clone.
    fn ComputeValue(&self, request: StyleValueRequest<'_, '_>) -> Result<(), CascadeFallback> {
        let mut request = request;
        if request.name.IsCustomProperty()
            && matches!(request.value.Payload(), CSSValuePayload::kUnparsedDeclarationClass(unparsed) if unparsed.data.NeedsVariableResolution())
        {
            // Resolve against the clone before the new declaration shadows
            // its original value, e.g. --size: var(--size).
            if let Some(value) = self.cascade.ResolveSubstitutions(&request) {
                request.value = value;
            }
        }
        request.Apply(self.cascade.as_ref())
    }

    fn DidDetach(&self, document: dom::Node) {
        self.adjuster.DidDetach(document);
        self.cascade.DidDetach(document);
    }
}
