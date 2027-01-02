// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Bind the live document, cascade environment and inherited colors to a style request.
use super::*;
use ::resolver::style_resolver::{
    engine::StyleResolutionResult, BaseStyleInputs, RuleMatchingInputs, StyleResolverInputs,
};

impl ResolverRuleSets {
    /// Bind the same active UA and author owners for every StyleRequest,
    /// including uncached parts. Each caller supplies its own parent and
    /// live collaborators and consumes the builder before committing it.
    pub(super) fn ResolveStyle<'a>(
        &self,
        engine: &dyn IStyleResolverEngine,
        matching: &'a dyn IStyleRuleMatchingEngine,
        state: &'a ::resolver::style_resolver::DocumentResolverState,
        document: &'a StyleDocument,
        element_index: usize,
        media: &'a MediaValuesCachedData,
        parent: Option<Persistent<ComputedStyle>>,
        collaborators: StyleResolverInputs<'a>,
    ) -> StyleResolutionResult {
        let inputs = BaseStyleInputs {
            matching: RuleMatchingInputs {
                document,
                element_index,
                media,
                html_user_agent_rules: self.html_user_agent.clone(),
                svg_user_agent_rules: self.svg_user_agent.clone(),
                mathml_user_agent_rules: self.mathml_user_agent.clone(),
                author_rule_sets: self.author.clone(),
            },
            parent,
            collaborators,
        };
        state.Resolve(inputs, engine, matching)
    }
}

// cpp: style_cascade.cc:2351-2390,2924-2930.  Environment lookup is supplied
// by the document host, while the style bits always belong to the current
// builder.  Keeping these per-cascade flags here prevents an environment owner
// from retaining or mutating a builder after the call returns.
pub(super) struct CascadeEnvironment<'a> {
    pub(super) upstream: Option<&'a dyn EnvironmentVariableResolver>,
    insets: [u32; 4],
    pub(super) has_env: Cell<bool>,
    pub(super) has_safe_area_bottom: Cell<bool>,
}

impl<'a> CascadeEnvironment<'a> {
    pub(super) fn new(
        upstream: Option<&'a dyn EnvironmentVariableResolver>,
        media: &MediaValuesCachedData,
    ) -> Self {
        let area = media.safe_area.unwrap_or_default();
        Self {
            upstream,
            insets: [area.top, area.right, area.bottom, area.left],
            has_env: Cell::new(false),
            has_safe_area_bottom: Cell::new(false),
        }
    }
    pub(super) fn ApplyState(&self, builder: &mut ComputedStyleBuilder) {
        if self.has_env.get() {
            builder.SetHasEnv();
        }
        if self.has_safe_area_bottom.get() {
            builder.SetHasEnvSafeAreaInsetBottom();
        }
    }
}

impl EnvironmentVariableResolver for CascadeEnvironment<'_> {
    fn ViewportSegmentsEnabled(&self) -> bool {
        self.upstream
            .is_some_and(EnvironmentVariableResolver::ViewportSegmentsEnabled)
    }
    fn ResolveEnvironmentVariable(
        &self,
        name: &foundation::AtomicString,
        indices: &[u32],
    ) -> Option<Rc<crate::css_values::CSSVariableData>> {
        self.has_env.set(true);
        if name == &foundation::AtomicString::from_str("safe-area-inset-bottom") {
            self.has_safe_area_bottom.set(true);
        }
        if let Some(source) = self.upstream {
            return source.ResolveEnvironmentVariable(name, indices);
        }
        // StyleEnvironmentVariables::ResolveVariable. Insets belong to the
        // view. An unobstructed view supplies zero for each of the four sides.
        use crate::css_value::CSSValuePayload;
        use crate::parser::{css_parser_mode::CSSParserMode, property_parser::ParseCustomProperty};
        if !indices.is_empty() {
            return None;
        }
        let index = [
            "safe-area-inset-top", "safe-area-inset-right",
            "safe-area-inset-bottom", "safe-area-inset-left",
        ].iter().position(|key| name == &foundation::AtomicString::from_str(key))?;
        let text = format!("{}px", self.insets[index]);
        let property = ParseCustomProperty(
            "--safe-area", &foundation::String::from(text.as_str()), false,
            CSSParserMode::kHTMLStandardMode,
        ).ok()?;
        let CSSValuePayload::kUnparsedDeclarationClass(value) = property.Value().Payload() else {
            return None;
        };
        Some(value.data.clone())
    }
    fn HasEnvironmentVariableReference(&self) -> bool {
        self.has_env.get()
    }
}

/// cpp: core/dom/text_link_colors.h:40-75 TextLinkColors, owned by Document and read by
/// StyleResolver for `color` / :link / :visited / :-webkit-activelink
/// (HTMLBodyElement::ParseAttribute writes the link colors; the resolver
/// reports the document text color through its BaseStyleMetrics).
#[derive(Default)]
pub(super) struct TextLinkColors {
    pub(super) text_link_text_color: Option<foundation::Color>,
    pub(super) link_color: Option<foundation::Color>,
    pub(super) visited_link_color: Option<foundation::Color>,
    pub(super) active_link_color: Option<foundation::Color>,
}

impl TextLinkColors {
    /// Keeps the text color a resolved style published.
    pub(super) fn Merge(
        &mut self,
        metrics: &crate::resolver::style_resolver::BaseStyleMetrics,
    ) {
        if let Some(color) = &metrics.text_link_text_color {
            self.text_link_text_color = Some(color.clone());
        }
    }
}

pub(super) fn ParseLegacyHTMLColor(value: &str) -> Option<foundation::Color> {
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
            crate::css_values::NamedColor(identifier.0)
        }
        _ => None,
    }
}

pub(super) fn DocumentBodyLinkColors(
    document: &StyleDocument,
) -> (
    Option<foundation::Color>,
    Option<foundation::Color>,
    Option<foundation::Color>,
) {
    // cpp: Document::body() (document.cc:4112-4124): the parser's body is a child of the
    // html documentElement. Look there first; only a document without one
    // falls back to the first body element in arena order, so an ordinary
    // style update does not scan every node for its TextLinkColors owner.
    let canonical_body = document.DocumentElement().and_then(|html| {
        document
            .Traverse(html, StyleRelation::Children).AsSlice()
            .iter()
            .copied()
            .find(|&child| document.Query(child).node.IsHTMLElement("body"))
    });
    let Some(body) = canonical_body.or_else(|| {
        (0..document.Query(document.Root()).DocumentInfo().node_count).find(|&index| document.Query(index).node.IsHTMLElement("body"))
    }) else {
        return (None, None, None);
    };
    let color = |name| {
        document
            .Query(body).node
            .FindAttribute(name)
            .and_then(|attribute| ParseLegacyHTMLColor(&attribute.value))
    };
    (color("link"), color("vlink"), color("alink"))
}

impl DocumentStyleEngine {
    // CSSFontSelector resolves a copy of the description independently for each
    // requested CSS family before selecting a face. The immutable family map
    // expresses that semantic boundary without exposing Style's registry or
    // live callbacks to FontEngine. The symbolic alternates remain canonical.
    pub(super) fn ResolveFontFeatureValues(&self, builder: &mut ComputedStyleBuilder) {
        let Some(registry) = self.font_feature_values.first() else {
            return;
        };
        // cpp: StyleBuilderConverter::ConvertFontVariantAlternates. There is
        // no family-dependent work when the computed value has no symbolic
        // alternates. Avoid cloning and restaging FontDescription for every
        // ordinary element on the document traversal.
        let Some(alternates) = builder
            .GetFontDescription()
            .FontVariantAlternatesValue()
            .cloned()
        else {
            return;
        };
        let mut description = builder.GetFontDescription().clone();
        let mut resolved = Vec::new();
        let mut family = Some(description.Family());
        while let Some(current) = family {
            let storage = registry.FontFeatureValuesForFamily(self.unicode.as_ref(), current.FamilyName());
            let alternate = alternates.Resolve(
                |name| storage.map_or_else(Vec::new, |s| s.ResolveStylistic(name)),
                |name| storage.map_or_else(Vec::new, |s| s.ResolveStyleset(name)),
                |name| storage.map_or_else(Vec::new, |s| s.ResolveCharacterVariant(name)),
                |name| storage.map_or_else(Vec::new, |s| s.ResolveSwash(name)),
                |name| storage.map_or_else(Vec::new, |s| s.ResolveOrnaments(name)),
                |name| storage.map_or_else(Vec::new, |s| s.ResolveAnnotation(name)),
            );
            resolved.push((
                current.FamilyName().clone(),
                alternate.GetResolvedFontFeatures().clone(),
            ));
            family = unsafe { current.Next().as_ref() };
        }
        description.SetResolvedFontFeaturesForFamilies(resolved.into());
        builder.StageFontDescription(description);
    }

}
