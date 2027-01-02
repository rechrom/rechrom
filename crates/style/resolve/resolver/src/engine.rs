// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink StyleResolver::ResolveStyle (style_resolver.cc:1378-1505).
//! Keep request validation and font use common to all selected engines.
//! The caller adjusts the returned builder, then takes its style once.
use crate::style_adjuster::engine::{IStyleAdjusterEngine, StyleAdjusterEngine};
pub use crate::style_cascade::engine::StyleValueRequest;
use crate::style_cascade::engine::{IStyleCascadeEngine, StyleCascadeEngine};
use crate::style_cascade::CascadeFallback;
pub use crate::style_resolver::StyleResolveRequest;
use crate::style_resolver::{
    BaseStyleOutput, ComputedStyleHandle, PageStyleRequest, RuleMatchingInputs,
    StyleResolutionFailure, StyleResolver, StyleResolverInputs, ViewportStyleRequest,
};
use layout_style::style::computed_style::ComputedStyleBuilder;
use matching::selector_checker::IStyleRuleMatchingEngine;
use style_parser::css_value::CSSValuePayload;
use crate::{SVGLengthRequest, SVGLengthResult};
use style_parser::css_parser_mode::CSSParserMode;
use style_contracts::style_document::StyleSamples;
use crate::style_cascade::{ActiveInterpolationsMap, InterpolationKind};

/// Borrowed for one non-empty effect stack. The maps keep animation and
/// transition priorities separate, including on generated pseudos.
pub struct SampledStyle<'a> {
    pub samples: &'a StyleSamples,
    pub mode: CSSParserMode,
    pub kind: InterpolationKind,
}

pub type InterpolationResult = Result<ActiveInterpolationsMap, Vec<CascadeFallback>>;

pub type StyleResolution = BaseStyleOutput<ComputedStyleBuilder>;
pub type StyleResolutionResult = Result<StyleResolution, Vec<StyleResolutionFailure>>;

/// One selected service handles ordinary elements, highlights, generated
/// pseudos, overscroll parents and uncached scrollbar parts. Return the
/// dependency facts together with the builder or reject the whole request.
// Kept: StyleResolver::ResolveStyle embedder service, default impl in resolver.
pub trait IStyleResolverEngine {
    fn ResolveSVGLengths(&self, request: SVGLengthRequest<'_>) -> SVGLengthResult;

    fn ParseInterpolations(&self, request: SampledStyle<'_>) -> InterpolationResult;

    /// HTMLBodyElement::ParseAttribute supplies the link colors for this document.
    fn ParseLegacyHTMLColor(&self, value: &str) -> Option<foundation::Color>;

    fn ResolveStyle(&self, request: StyleResolveRequest<'_>) -> StyleResolutionResult;

    /// Resolve the LayoutView style after element updates and on clean
    /// passes. The document owns the commit and Layout notification.
    fn ResolveViewportStyle(&self, request: ViewportStyleRequest<'_>) -> ComputedStyleHandle;

    /// Match page selectors and cascade into an anonymous block.
    fn ResolvePageStyle(
        &self,
        request: PageStyleRequest<'_>,
    ) -> Result<ComputedStyleHandle, Vec<CascadeFallback>>;

    /// StyleResolver::ComputeValue on a clone, without matching or publication.
    fn ComputeValue(&self, request: StyleValueRequest<'_, '_>) -> Result<(), CascadeFallback>;

    /// Release only this document. Other frames can share this instance.
    fn DidDetach(&self, _document: style_contracts::Node) {}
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
            Box::new(StyleCascadeEngine::default()),
            Box::new(StyleAdjusterEngine::default()),
        )
    }
}

impl IStyleResolverEngine for StyleResolverEngine {
    fn ResolveSVGLengths(&self, request: SVGLengthRequest<'_>) -> SVGLengthResult {
        request.Resolve()
    }

    fn ParseInterpolations(&self, request: SampledStyle<'_>) -> InterpolationResult {
        use crate::style_cascade::{ParseAnimationInterpolations, ParseTransitionInterpolations};
        match request.kind {
            InterpolationKind::Invalidatable => ParseAnimationInterpolations(request.samples, request.mode),
            InterpolationKind::Transition => ParseTransitionInterpolations(request.samples, request.mode),
        }
    }

    fn ParseLegacyHTMLColor(&self, value: &str) -> Option<foundation::Color> {
        use style_parser::property_parser::ParseProperty;
        use style_values::CSSPropertyID;
        let properties = ParseProperty(
            CSSPropertyID::kColor,
            &foundation::String::from(value),
            false,
            CSSParserMode::kHTMLQuirksMode,
        )
        .ok()?;
        let value = properties
            .iter()
            .find(|property| property.PropertyID() == CSSPropertyID::kColor)?
            .Value();
        match value.Payload() {
            CSSValuePayload::kColorClass(color) => Some(color.0.clone()),
            CSSValuePayload::kIdentifierClass(identifier) => {
                style_parser::css_values::NamedColor(identifier.0)
            }
            _ => None,
        }
    }

    fn ResolvePageStyle(
        &self,
        request: PageStyleRequest<'_>,
    ) -> Result<ComputedStyleHandle, Vec<CascadeFallback>> {
        request.Resolve(self.cascade.as_ref())
    }

    fn ResolveViewportStyle(&self, request: ViewportStyleRequest<'_>) -> ComputedStyleHandle {
        request.Propagate()
    }

    fn ResolveStyle(&self, request: StyleResolveRequest<'_>) -> StyleResolutionResult {
        request.ResolveWith(self)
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

    fn DidDetach(&self, document: style_contracts::Node) {
        self.adjuster.DidDetach(document);
        self.cascade.DidDetach(document);
    }
}
