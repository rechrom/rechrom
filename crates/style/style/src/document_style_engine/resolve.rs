// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Per-element style resolution: rule collection, cascade environment,
//! pseudo-element and scrollbar styles (Blink StyleResolver,
//! ElementRuleCollector, StyleCascade).
#![allow(non_snake_case)]
use super::*;

/// The retained parsed MediaQuerySet of an owner media condition (Blink
/// keeps it on the owner's MediaQuerySet). Looked up by borrow first: a
/// per-element request allocates no key for a condition already parsed.
pub(super) fn CachedMediaQuerySet<V>(
    cache: &mut HashMap<std::string::String, Rc<V>>,
    condition: &str,
    parse: impl FnOnce() -> V,
) -> Rc<V> {
    if let Some(query) = cache.get(condition) {
        return query.clone();
    }
    cache
        .entry(condition.to_owned())
        .or_insert_with(|| Rc::new(parse()))
        .clone()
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

pub(super) struct MatchedRule {
    /// DefaultPseudoElementStyle is admitted only for an actual pseudo style
    /// request; its defaults do not advertise author pseudos on the origin.
    pub(super) user_agent_pseudo_sheet: bool,
    pub(super) specificity: u32,
    pub(super) proximity: u32,
    pub(super) rule_identity: crate::resolver::style_resolver::MatchedRuleIdentity,
    /// Exact entry emitted by SortAndTransferMatchedRules.
    pub(super) transferred: Option<crate::resolver::match_result::MatchedProperties>,
}

pub(super) struct CollectedRules {
    pub(super) serialization_declarations:
        Vec<crate::serialization_style_query::SerializationDeclaration>,
    pub(super) rules: Vec<MatchedRule>,
}

pub(super) struct ResolvedPseudoOutput {
    pub(super) pseudo: PseudoElement,
    pub(super) custom_properties: Rc<CustomProperties>,
}

/// A trace span opened late and closed when its owner goes out of scope.
/// Declared before a group of locals, it is dropped after them, so the span
/// opened by `Begin` at the end of the work covers exactly the destruction
/// of those locals (resolver inputs, per-element scratch), which no other
/// span attributes.
#[derive(Default)]
pub(super) struct DeferredSpan(Option<browser_tracing::Span>);

impl DeferredSpan {
    pub(super) fn Begin(&mut self, category: &'static str, name: &'static str) {
        self.0 = Some(browser_tracing::span(category, name));
    }
}

pub(super) fn ConsumeMatchedRuleCollection(
    stats: &mut TranslatedRuleShadowStats,
    sheets: &[(&CSSStyleSheet, CascadeOrigin)],
    rule_sets_consulted: usize,
    _tree_scope_root: Option<usize>,
    collection: style_resolve::element_rule_collector::RuleMatchCollection,
    direct_rules: &mut Vec<MatchedRule>,
    serialization_declarations: &mut Vec<
        crate::serialization_style_query::SerializationDeclaration,
    >,
) {
    serialization_declarations.extend(collection.serialization_declarations);
    let report = collection.report;
    stats.rule_sets_consulted += rule_sets_consulted;
    stats.translated_collector_calls += report.collector_invocations;
    stats.translated_property_sets_transferred += report.transferred_property_sets;
    stats.translated_property_sets_consumed += collection.rules.len();
    stats.candidates_considered += report.candidates_considered;
    stats.selector_matches += report.selector_matches;
    for transferred in collection.rules {
        stats.typed_declarations_used += 1;
        direct_rules.push(MatchedRule {
            user_agent_pseudo_sheet: transferred.matched.data_.origin == CascadeOrigin::kUserAgent
                && sheets[transferred.sheet_index].0.UserAgentStyleSheetRole()
                    == Some(CSSUserAgentStyleSheetRole::kMarker),
            specificity: transferred.specificity,
            proximity: transferred.proximity,
            rule_identity: crate::resolver::style_resolver::MatchedRuleIdentity {
                sheet_identity: sheets[transferred.sheet_index].0.Identity(),
                sheet_revision: sheets[transferred.sheet_index].0.Revision(),
                rule_identity: transferred.rule_identity,
            },
            transferred: Some(transferred.matched),
        });
    }
}

// A style request names a pseudo on the originating element, never a DOM query
// for a synthetic element. Other pseudo families require their own lifecycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum PseudoStyleKind {
    Before,
    After,
    FirstLetter,
    Placeholder,
    Marker,
    BeforeMarker,
    AfterMarker,
    /// Element::UpdateBackdropPseudoElement (element.cc:10641-10678): the
    /// ::backdrop of an element in the top layer.
    Backdrop,
    /// Element::UpdatePseudoElement(kPseudoIdScrollMarkerGroupBefore /
    /// After) (element.cc:5394-5395,5435-5436): the ::scroll-marker-group of a
    /// scroll container (or the document element) whose scroll-marker-group
    /// is before / after.
    ScrollMarkerGroupBefore,
    ScrollMarkerGroupAfter,
    /// Element::UpdatePseudoElement(kPseudoIdScrollMarker) (element.cc:
    /// 5406-5407): generated only below a scroller with a scroll-marker-group
    /// (StyleRecalcContext::has_scroller_ancestor_with_scroll_marker_group_
    /// property).
    ScrollMarker,
}

/// `StyleResolver::ForEachUARulesForElement` selects exactly one namespace
/// default sheet before matching. Preserve that owner boundary so MathML's
/// universal rules do not leak into HTML/SVG and SVG tag rules cannot match
/// same-named elements outside the SVG namespace.
pub(super) fn UserAgentSheetAppliesToDocument(
    sheet: &CSSStyleSheet,
    document: &Document,
    media: &MediaValuesCachedData,
    namespace: DOMNamespace,
) -> bool {
    match sheet.UserAgentStyleSheetRole() {
        Some(CSSUserAgentStyleSheetRole::kHTML) => namespace == DOMNamespace::kHTML,
        Some(CSSUserAgentStyleSheetRole::kHTMLQuirks) => {
            namespace == DOMNamespace::kHTML
                && document.GetCompatibilityMode() == CompatibilityMode::kQuirks
        }
        Some(CSSUserAgentStyleSheetRole::kForcedColors) => {
            namespace == DOMNamespace::kHTML
                && media.forced_colors == crate::media_queries::forced_colors::ForcedColors::kActive
        }
        // CSSDefaultStyleSheets::marker_style_sheet_ is selected by pseudo
        // request rather than originating-element namespace. Its selectors
        // restrict the sheet to ::marker (including nested marker forms).
        Some(CSSUserAgentStyleSheetRole::kMarker | CSSUserAgentStyleSheetRole::kOverscroll) => true,
        Some(CSSUserAgentStyleSheetRole::kFullscreen) => document.HasFullscreenElements(),
        Some(CSSUserAgentStyleSheetRole::kMediaControls) => namespace == DOMNamespace::kHTML,
        Some(CSSUserAgentStyleSheetRole::kSVG) => namespace == DOMNamespace::kSVG,
        Some(CSSUserAgentStyleSheetRole::kMathML) => namespace == DOMNamespace::kMathML,
        // Untyped UA input is the HTML default supplied by standalone callers.
        // Browser-owned sheets always carry an explicit role.
        None => true,
    }
}

impl PseudoStyleKind {
    pub(super) const DIRECT: [Self; 9] = [
        Self::Before,
        Self::After,
        Self::FirstLetter,
        Self::Placeholder,
        Self::Marker,
        Self::Backdrop,
        Self::ScrollMarkerGroupBefore,
        Self::ScrollMarkerGroupAfter,
        Self::ScrollMarker,
    ];
    pub(super) const MATCH_TARGETS: [Self; 11] = [
        Self::Before,
        Self::After,
        Self::FirstLetter,
        Self::Placeholder,
        Self::Marker,
        Self::BeforeMarker,
        Self::AfterMarker,
        Self::Backdrop,
        Self::ScrollMarkerGroupBefore,
        Self::ScrollMarkerGroupAfter,
        Self::ScrollMarker,
    ];
    /// The PseudoElement's own PseudoId (PseudoElement::GetPseudoId): the
    /// DOM owner's identity and CanGeneratePseudoElement's argument.
    pub(super) fn Id(self) -> PseudoId {
        match self {
            Self::Before => PseudoId::kPseudoIdBefore,
            Self::After => PseudoId::kPseudoIdAfter,
            Self::FirstLetter => PseudoId::kPseudoIdFirstLetter,
            Self::Placeholder => PseudoId::kPseudoIdPlaceholder,
            Self::Marker => PseudoId::kPseudoIdMarker,
            Self::BeforeMarker | Self::AfterMarker => PseudoId::kPseudoIdMarker,
            Self::Backdrop => PseudoId::kPseudoIdBackdrop,
            Self::ScrollMarkerGroupBefore => PseudoId::kPseudoIdScrollMarkerGroupBefore,
            Self::ScrollMarkerGroupAfter => PseudoId::kPseudoIdScrollMarkerGroupAfter,
            Self::ScrollMarker => PseudoId::kPseudoIdScrollMarker,
        }
    }

    /// PseudoElement::GetPseudoIdForStyling (pseudo_element.cc:76-87,
    /// 327-329, ResolvePseudoIdAlias): both ::scroll-marker-group owners are
    /// styled, matched and cached as kPseudoIdScrollMarkerGroup.
    pub(super) fn StylingId(self) -> PseudoId {
        match self {
            Self::ScrollMarkerGroupBefore | Self::ScrollMarkerGroupAfter => {
                PseudoId::kPseudoIdScrollMarkerGroup
            }
            kind => kind.Id(),
        }
    }

    pub(super) fn IsScrollMarkerGroup(self) -> bool {
        matches!(self, Self::ScrollMarkerGroupBefore | Self::ScrollMarkerGroupAfter)
    }

    pub(super) fn IsNestedMarker(self) -> bool {
        matches!(self, Self::BeforeMarker | Self::AfterMarker)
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
    document: &Document,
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
            .Node(html)
            .Children()
            .iter()
            .copied()
            .find(|&child| document.Node(child).IsHTMLElement("body"))
    });
    let Some(body) = canonical_body.or_else(|| {
        (0..document.NodeCount()).find(|&index| document.Node(index).IsHTMLElement("body"))
    }) else {
        return (None, None, None);
    };
    let color = |name| {
        document
            .Node(body)
            .FindAttribute(name)
            .and_then(|attribute| ParseLegacyHTMLColor(&attribute.value))
    };
    (color("link"), color("vlink"), color("alink"))
}

// svg_length_context.cc:55-94. The package boundary schedules the source
// substitution/parse at Style's existing SVG resource publication point; the
// authored SVGLength retains the resulting compiled value owner.
pub(super) fn ResolveSVGMarkerLengthValues(
    document: &Document,
    node: usize,
    context: &crate::container_query_evaluator::ContainerQueryEvaluator<'_>,
) -> Result<Arc<layout_style::css::svg_length_value::SVGMarkerLengthValues>, DocumentStyleError> {
    let inputs = document.Node(node).SVGMarkerLengthInputs();
    if !inputs.HasUnparsed() {
        return Ok(inputs.Fallback());
    }
    let [width, height, ref_x, ref_y]: [Arc<_>; 4] =
        ResolveSVGLengthInputs(document, node, context, &inputs.Values())?
            .try_into()
            .expect("four marker lengths");
    Ok(Arc::new(
        layout_style::css::svg_length_value::SVGMarkerLengthValues {
            width,
            height,
            ref_x,
            ref_y,
        },
    ))
}

// The same SVGLengthContext::MaybeResolveUnparsedValue substitution for a
// <filter> element's or filter primitive's x, y, width and height
// (LayoutSVGResourceContainer::ResolveRectangle reads them through
// SVGLength::ConvertToLength, svg_length.cc:140-150).
pub(super) fn ResolveSVGRegionLengthValues(
    document: &Document,
    node: usize,
    context: &crate::container_query_evaluator::ContainerQueryEvaluator<'_>,
) -> Result<Option<Arc<layout_style::css::svg_length_value::SVGRegionLengthValues>>, DocumentStyleError>
{
    let Some(inputs) = document.Node(node).SVGRegionLengthInputs() else {
        return Ok(None);
    };
    if !inputs.HasUnparsed() {
        return Ok(Some(inputs.Fallback()));
    }
    let fields = [&inputs.x, &inputs.y, &inputs.width, &inputs.height];
    let present: Vec<_> = fields.into_iter().filter_map(Option::as_ref).collect();
    let mut resolved = ResolveSVGLengthInputs(document, node, context, &present)?.into_iter();
    let mut next = |value: &Option<style_parser::svg_length_parser::SVGLengthInput>| {
        value.as_ref().and_then(|_| resolved.next())
    };
    let x = next(&inputs.x);
    let y = next(&inputs.y);
    let width = next(&inputs.width);
    let height = next(&inputs.height);
    Ok(Some(Arc::new(
        layout_style::css::svg_length_value::SVGRegionLengthValues {
            x,
            y,
            width,
            height,
        },
    )))
}

fn ResolveSVGLengthInputs(
    document: &Document,
    node: usize,
    context: &crate::container_query_evaluator::ContainerQueryEvaluator<'_>,
    inputs: &[&style_parser::svg_length_parser::SVGLengthInput],
) -> Result<Vec<Arc<crate::css_numeric_literal_value::CSSNumericLiteralValue>>, DocumentStyleError>
{
    use style_parser::svg_length_parser::SVGLengthInput;
    let empty = CustomProperties::default();
    let custom = context.custom(node).unwrap_or(&empty);
    let mode = match document.GetCompatibilityMode() {
        CompatibilityMode::kQuirks => {
            crate::parser::css_parser_mode::CSSParserMode::kHTMLQuirksMode
        }
        _ => crate::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode,
    };
    // svg_length_context.cc:65-85 creates StyleResolverState for the SVG
    // context element. Use that same actual element and null namespace lookup;
    // LowercaseIfNecessary applies only to HTML elements in HTML documents.
    let attribute_source = PersistentAttributeSource::new(
        document,
        node,
        document.Node(node).Namespace() == DOMNamespace::kHTML,
    );
    let attribute_state = AttributeResolutionState::new();
    // Fixed revision's ordinary branch: CSSArgumentGrammar is a test-only
    // feature. The shared resolver supports raw-string/default, dimension-unit
    // and number, including fallback/attr taint/cycles. Its unported type()
    // CSSSyntaxDefinition branch remains an explicit typed Unsupported.
    let attributes = AttributeResolver::new(&attribute_source, &attribute_state, false);
    let substitution = SubstitutionContext {
        environment: context.environment,
        attributes: Some(&attributes),
    };
    let resolve = |value: &SVGLengthInput| -> Result<
        Arc<crate::css_numeric_literal_value::CSSNumericLiteralValue>,
        DocumentStyleError,
    > {
        Ok(match value {
            SVGLengthInput::Numeric(value)=>Arc::clone(value),
            SVGLengthInput::Unparsed(value)=>match custom.SubstituteWithContext(&value.data,substitution){
                Ok(data)=>value.ResolveTokens(data,mode),
                Err(crate::resolver::style_builder::custom_properties::VariableResolutionError::Unsupported(operation))=>
                    return Err(DocumentStyleError::Unsupported(operation)),
                Err(_)=>value.Unresolved(),
            },
        })
    };
    inputs.iter().map(|value| resolve(*value)).collect()
}

// SVGMarkerElement's animated lengths (markerWidth, markerHeight, refX,
// refY) resolved against the marker's style, with the container sizes they
// read (SVGLengthContext::ResolveValue). SVG paint servers, masks and
// patterns are not resolved here: their clients read the live
// LayoutSVGResource* containers.
pub(super) fn ResolveSVGMarkerLengths(
    document: &Document,
    resident_svg_styles: &HashSet<usize>,
    changed_style_nodes: &HashSet<usize>,
    containers: &crate::container_query_evaluator::ContainerQueryEvaluator<'_>,
    stats: &mut StyleUpdateStats,
    impact: &mut StyleUpdateImpact,
) -> Result<Vec<(usize, ResolvedStyleResources)>, DocumentStyleError> {
    let mut trace = browser_tracing::span("style_resolve", "StyleEngine.ResolveSVGMarkerLengths");
    let mut updates = Vec::new();
    let mut markers = 0;
    for node in resident_svg_styles.iter().copied() {
        // SVGMarkerElement's lengths, and the x/y/width/height of a <filter>
        // element or filter primitive.
        let is_marker = document.Node(node).IsElement("marker", DOMNamespace::kSVG);
        if !is_marker && document.Node(node).SVGRegionLengthInputs().is_none() {
            continue;
        }
        let Some(current) = document.ResolvedStyleFor(node) else {
            continue;
        };
        markers += 1;
        let computed_style = unsafe { current.computed_style_owner.Get().as_ref() };
        let (resolved_marker_lengths, resolved_region_lengths) = if is_marker {
            (Some(ResolveSVGMarkerLengthValues(document, node, containers)?), None)
        } else {
            (None, ResolveSVGRegionLengthValues(document, node, containers)?)
        };
        let uses_unit = |unit| {
            resolved_marker_lengths
                .as_ref()
                .is_some_and(|values| values.UsesUnit(unit))
                || resolved_region_lengths
                    .as_ref()
                    .is_some_and(|values| values.UsesUnit(unit))
        };
        let length_container_sizes = {
            use layout_style::css::css_primitive_value::UnitType::*;
            let horizontal = computed_style
                .expect("retained SVG style")
                .IsHorizontalWritingMode();
            let both = uses_unit(kContainerMin) || uses_unit(kContainerMax);
            let width = both
                || uses_unit(kContainerWidth)
                || uses_unit(if horizontal {
                    kContainerInlineSize
                } else {
                    kContainerBlockSize
                });
            let height = both
                || uses_unit(kContainerHeight)
                || uses_unit(if horizontal {
                    kContainerBlockSize
                } else {
                    kContainerInlineSize
                });
            let parent = containers.FlatTreeParentElement(node);
            Some(
                layout_style::css::css_to_length_conversion_data::ContainerSizes::PreCached(
                    parent
                        .filter(|_| width)
                        .and_then(|parent| containers.ContainerUnitSizeForAxis(parent, true)),
                    parent
                        .filter(|_| height)
                        .and_then(|parent| containers.ContainerUnitSizeForAxis(parent, false)),
                ),
            )
        };
        let current_resources = document.ResolvedStyleResourcesFor(node);
        if current_resources.svg_length_container_sizes == length_container_sizes
            && current_resources.svg_marker_resolved_lengths == resolved_marker_lengths
            && current_resources.svg_region_resolved_lengths == resolved_region_lengths
        {
            continue;
        }
        let mut updated = current_resources.clone();
        updated.svg_length_container_sizes = length_container_sizes;
        updated.svg_marker_resolved_lengths = resolved_marker_lengths;
        updated.svg_region_resolved_lengths = resolved_region_lengths;
        impact.layout = true;
        impact.paint = true;
        updates.push((node, updated));
    }
    trace.set("arena_nodes", document.NodeCount() as f64);
    trace.set("markers", markers as f64);
    trace.set("updated", updates.len() as f64);
    if updates.is_empty() {
        return Ok(updates);
    }
    for (node, _) in &updates {
        if !changed_style_nodes.contains(node) {
            stats.changed_nodes += 1;
        }
    }
    // The retained client set is unordered. Normalize this small exceptional
    // pass so Layout still receives parent-first changes.
    updates.sort_by_cached_key(|(node, _)| {
        let mut depth = 0;
        let mut current = Some(*node);
        while let Some(index) = current {
            depth += 1;
            current = document.FlatTreeParentElement(index);
        }
        (depth, document.Node(*node).Id())
    });
    Ok(updates)
}

pub(super) fn ApplyTextControlInnerEditorCustomStyle(
    document: &Document,
    element: usize,
    builder: &mut ComputedStyleBuilder,
) {
    let Some(host) = document.TextControlInnerEditorHost(element) else {
        return;
    };
    let host_node = document.Node(host);
    let read_only = host_node.FindAttribute("disabled").is_some()
        || host_node.FindAttribute("readonly").is_some();
    builder.SetUserSelect(EUserSelect::kText);
    builder.SetUserModify(if read_only {
        EUserModify::kReadOnly
    } else {
        EUserModify::kReadWritePlaintextOnly
    });
    builder.SetDisplay(EDisplay::kBlock);
    builder.SetShouldIgnoreOverflowPropertyForInlineBlockBaseline();
    if !host_node.IsElement("textarea", DOMNamespace::kHTML) {
        builder.SetHasLineIfEmpty(true);
        builder.SetWhiteSpace(EWhiteSpace::kPre);
        builder.SetOverflowWrap(EOverflowWrap::kNormal);
        builder.SetOverflowX(EOverflow::kScroll);
        builder.SetOverflowY(EOverflow::kScroll);
        builder.SetScrollbarWidth(EScrollbarWidth::kNone);
        builder.SetDisplay(EDisplay::kFlowRoot);
    }
    // cpp: TextControlInnerEditorElement::CustomStyleForLayoutObject. The
    // custom style installs user-modify after normal resolver adjustment, so
    // Chromium explicitly reapplies its editing-only white-space adjustment.
    style_resolve::style_adjuster::AdjustStyleForEditingValues(builder);
    builder.SetOpacity(if document.TextControlInnerEditorIsVisible(element) {
        1.0
    } else {
        0.0
    });
}

// cpp: text_control_inner_elements.cc:50-71 EditingViewPortElement::
// CustomStyleForLayoutObject: the text field's editing view port (inheriting
// from its shadow host, see the recalc parent) fills the decoration
// container's free inline space and is never editable itself. The host's
// applied text decorations reach it through that inherited parent.
pub(super) fn ApplyEditingViewPortCustomStyle(
    document: &Document,
    element: usize,
    builder: &mut ComputedStyleBuilder,
) {
    if document.TextControlEditingViewportHost(element).is_none() {
        return;
    }
    builder.SetFlexGrow(1.0);
    builder.SetMinWidth(&foundation::Length::Fixed(0.0));
    builder.SetMinHeight(&foundation::Length::Fixed(0.0));
    builder.SetDisplay(EDisplay::kBlock);
    builder.SetDirection(foundation::TextDirection::kLtr);
    builder.SetUserModify(EUserModify::kReadOnly);
}

// text_utils.cc14-24: use original style before inherited child style exists.
pub(super) struct DateTimeTextMetrics<'a>(
    pub(super) Option<&'a dyn style_builder::FontMetricsResolver>,
);

impl dom::persistent_document::DateTimeCustomStyleTextMetrics for DateTimeTextMetrics<'_> {
    fn TextWidth(
        &self,
        text: &[u16],
        original: &ComputedStyle,
    ) -> Result<f32, dom::persistent_document::DateTimeCustomStyleError> {
        use dom::persistent_document::DateTimeCustomStyleError as E;
        if text.is_empty() {
            return Ok(0.);
        }
        let resolver = self.0.ok_or(E::FontUnavailable)?;
        let direction = font_engine::embedder::PlainTextPainter::BaseDirection(text);
        match resolver.TextWidth(
            original.GetFontDescription(),
            text,
            direction,
            original.RtlOrdering() == style_values::EOrder::kVisual,
        ) {
            font_engine::FontCompute::Ready(width) => Ok(width),
            font_engine::FontCompute::Pending(_) => Err(E::FontPending),
            font_engine::FontCompute::Error(_) => Err(E::FontUnavailable),
        }
    }
}

/// The slot of CollectRules' per-origin RuleSet input lists for `origin`:
/// StyleResolver::MatchUARules, MatchUserRules and MatchAuthorRules
/// (style_resolver.cc:715-879) each match one origin's sheets.
fn CollectRulesOriginSlot(origin: CascadeOrigin) -> Option<usize> {
    match origin {
        CascadeOrigin::kUserAgent => Some(0),
        CascadeOrigin::kUser => Some(1),
        CascadeOrigin::kAuthor => Some(2),
        _ => None,
    }
}

/// cpp: ScopedStyleResolver::ForEachImplicitScopeTrigger
/// (scoped_style_resolver.cc:453-485) / ImplicitScopeTrigger. Blink reaches a
/// sheet's owner parent (or the adopting TreeScope's host) only from
/// StyleScopeData::TriggersScope, i.e. only for a RuleSet holding an implicit
/// @scope. ImplicitScopeRoots ignores the trigger of every other RuleSet, so
/// it is not computed for them: no owner-node lookup or
/// ParentOrShadowHostElement walk per sheet per request.
fn ImplicitScopeTriggerForRuleSet(
    document: &Document,
    sheet: &CSSStyleSheet,
    rule_set: &crate::rule_set::RuleSet,
    scope_root: usize,
) -> Option<usize> {
    let has_implicit_scope = rule_set.ScopeIntervals().iter().any(|interval| {
        let mut scope = interval.value.as_deref();
        while let Some(current) = scope {
            if current.IsImplicit() {
                return true;
            }
            scope = current.Parent();
        }
        false
    });
    if !has_implicit_scope {
        return None;
    }
    if document.IsStyleSheetAdoptedByTreeScope(sheet.Identity(), scope_root) {
        document.AdoptedStyleSheetImplicitScopeTrigger(sheet.Identity(), scope_root)
    } else {
        document
            .FindNodeById(sheet.owner_node_id)
            .and_then(|owner| document.ParentOrShadowHostElement(owner))
    }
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
            let storage = registry.FontFeatureValuesForFamily(current.FamilyName());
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
        style_builder::StageFontDescription(builder, &description);
    }

    pub(super) fn CollectRules(
        &mut self,
        document: &Document,
        index: usize,
        media: &MediaValuesCachedData,
        sheets: &[(&CSSStyleSheet, CascadeOrigin)],
        scoped_sheets: &HashMap<usize, Vec<(&CSSStyleSheet, CascadeOrigin)>>,
        pseudo: Option<PseudoStyleKind>,
        computed_style: Option<&NodeComputedStyleMap>,
        custom: Option<&NodeCustomPropertiesMap>,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
        serialization_scope: Option<crate::serialization_style_query::SerializationRuleScope>,
    ) -> Result<CollectedRules, DocumentStyleError> {
        // The ordinary cascade shares this collector with EditingStyle.
        let serialization_scope = if crate::editing_style::ENABLED {
            serialization_scope
        } else {
            None
        };
        let for_serialization = serialization_scope.is_some();
        let mut trace = browser_tracing::span("style_match", "StyleEngine.CollectRules");
        trace.set("node_id", document.Node(index).Id() as f64);
        trace.set("pseudo", pseudo.map_or(0, |kind| kind.Id().value()) as f64);
        trace.set("sheets", sheets.len() as f64);
        let node = document.Node(index);
        let values = DocumentMediaValues::new(document, media);
        let evaluator = crate::media_queries::MediaQueryEvaluator::new(&values);
        // cpp: StyleResolver::MatchAllRules (style_resolver.cc:715-879) walks
        // the TreeScope's retained ScopedStyleResolver sheets for each origin;
        // it builds no per-element set of rejected sheets. The owner media of
        // each sheet is evaluated where the sheet is visited below, and the
        // element's TreeScope root is read once, not once per sheet.
        let element_scope_root = document.TreeScopeRoot(index);
        // cpp: ElementRuleCollector / MatchResult keep their candidate vectors
        // as reused members. The per-origin RuleSet inputs are the engine's
        // retained buffers, emptied (keeping capacity) on every request and
        // returned to the engine below.
        let mut origin_inputs = std::mem::take(&mut self.collect_rules_origin_inputs);
        for inputs in origin_inputs.iter_mut() {
            inputs.clear();
        }
        let mut cascade_result = MatchResult::default();
        let mut direct_rules = Vec::new();
        let mut serialization_declarations = Vec::new();
        {
            let container_runtime =
                crate::container_query_evaluator::ContainerQueryEvaluator {
                    document,
                    media,
                    states: &self.container_states,
                    snapped_dependencies: None,
                    stored_custom: &self.custom_properties,
                    current_styles: computed_style,
                    current_custom: custom,
                    environment: environment_variables,
                    registered: Some(&self.property_registry),
                };
            self.translated_rule_shadow_stats.elements_probed += 1;
            let pseudo_request = match pseudo {
                None => style_resolve::element_rule_collector::StyleRequest::Element(),
                Some(PseudoStyleKind::BeforeMarker) => {
                    style_resolve::element_rule_collector::StyleRequest::NestedPseudo(
                        PseudoId::kPseudoIdBefore,
                        PseudoId::kPseudoIdMarker,
                    )
                }
                Some(PseudoStyleKind::AfterMarker) => {
                    style_resolve::element_rule_collector::StyleRequest::NestedPseudo(
                        PseudoId::kPseudoIdAfter,
                        PseudoId::kPseudoIdMarker,
                    )
                }
                // PseudoElement::CustomStyleForLayoutObject requests
                // GetPseudoIdForStyling (pseudo_element.cc:380-397).
                Some(pseudo) => style_resolve::element_rule_collector::StyleRequest::Pseudo(
                    pseudo.StylingId(),
                    None,
                ),
            };
            let defer_author_until_after_slotted = pseudo.is_some_and(|kind| {
                kind.Id()
                    == layout_style::style::computed_style_constants::PseudoId::kPseudoIdPlaceholder
            });
            // One pass over the active sheets sorts each applicable RuleSet
            // into its origin's input list (UA, user, author), in active-sheet
            // order, as the ScopedStyleResolver / CSSDefaultStyleSheets lists
            // StyleResolver::MatchUARules / MatchUserRules / MatchAuthorRules
            // iterate already are.
            for (sheet_index, &(sheet, origin)) in sheets.iter().enumerate() {
                if serialization_scope.is_some_and(|scope| !scope.Includes(origin)) {
                    continue;
                }
                let key = (sheet.Identity(), sheet.Revision());
                let Some(typed) = self.typed_sheets.get(&key) else {
                    continue;
                };
                let expected_mode = if for_serialization && origin == CascadeOrigin::kUser {
                    Some(typed.contents.ParserContext().Mode())
                } else {
                    ExpectedSheetParserMode(document, origin)
                };
                let Some(expected_mode) = expected_mode else {
                    continue;
                };
                let Some(rule_set) = self.translated_rule_sets.get(&key) else {
                    continue;
                };
                if typed.contents.ParserContext().Mode() != expected_mode {
                    continue;
                }
                if !sheet.owner_media_conditions.iter().all(|condition| {
                    let query = CachedMediaQuerySet(&mut self.media_query_cache, condition, || {
                        ParseMediaQuerySet(condition)
                    });
                    evaluator.Eval(query.as_ref())
                }) {
                    self.translated_rule_shadow_stats.skipped_owner_media += 1;
                    continue;
                }
                if origin == CascadeOrigin::kUserAgent
                    && !UserAgentSheetAppliesToDocument(sheet, document, media, node.Namespace())
                {
                    continue;
                }
                let Some(slot) = CollectRulesOriginSlot(origin) else {
                    continue;
                };
                origin_inputs[slot].push(style_resolve::element_rule_collector::RuleSetInput {
                    sheet_index,
                    rule_set: rule_set.clone(),
                    implicit_scope_trigger: ImplicitScopeTriggerForRuleSet(
                        document,
                        sheet,
                        rule_set,
                        element_scope_root,
                    ),
                });
            }
            for origin in [
                CascadeOrigin::kUserAgent,
                CascadeOrigin::kUser,
                CascadeOrigin::kAuthor,
            ] {
                if (origin == CascadeOrigin::kUser && !for_serialization)
                    || serialization_scope.is_some_and(|scope| !scope.Includes(origin))
                {
                    continue;
                }
                if origin == CascadeOrigin::kAuthor
                    && (pseudo.is_none() || defer_author_until_after_slotted)
                {
                    // Element author rules are scheduled with the shadow
                    // special buckets below. For ordinary elements this lets
                    // :host::part share the same transfer batch. For a
                    // retained ::placeholder implementation element, Blink
                    // matches slotted scopes first and the originating host's
                    // outer author scope second (style_resolver.cc:1043-1048).
                    continue;
                }
                let inputs = &origin_inputs[CollectRulesOriginSlot(origin)
                    .expect("UA, user and author origins have input lists")];
                let collection =
                    style_resolve::element_rule_collector::CollectRuleMatchesIntoWithPurpose(
                        inputs,
                        document,
                        index,
                        &mut self.selectors.borrow_mut(),
                        origin,
                        &pseudo_request,
                        Some(&container_runtime),
                        &mut cascade_result,
                        for_serialization,
                        Some(&self.rule_set_input_preparations),
                    );
                ConsumeMatchedRuleCollection(
                    &mut self.translated_rule_shadow_stats,
                    sheets,
                    inputs.len(),
                    (origin == CascadeOrigin::kAuthor).then(|| document.TreeScopeRoot(index)),
                    collection,
                    &mut direct_rules,
                    &mut serialization_declarations,
                );
            }

            let shadow_matching_index = if pseudo.is_none() {
                Some(index)
            } else if pseudo.is_some_and(|kind| {
                kind.Id() == layout_style::style::computed_style_constants::PseudoId::kPseudoIdPlaceholder
            }) {
                document.UAShadowPseudoElement(index, "-webkit-input-placeholder")
            } else {
                None
            };
            if let Some(shadow_matching_index) = shadow_matching_index.filter(|_| {
                serialization_scope.is_none_or(|scope| scope.Includes(CascadeOrigin::kAuthor))
            }) {
                // cpp: style_resolver.cc:946-955,969-1030. Part names are
                // retained across every OwnerShadowHost boundary. Each host's
                // exportparts map is applied before entering the next outer
                // TreeScope; absent maps terminate exposure.
                let part_rule_scopes = pseudo.is_none().then(|| {
                    style_resolve::element_rule_collector::PartRuleScopes(document, index)
                });
                let current_part_names = part_rule_scopes
                    .as_ref()
                    .and_then(|scopes| scopes.first())
                    .map(|(_, names)| names.clone());

                let mut collect_scope = |
                    scope_root: usize,
                    pass: style_resolve::element_rule_collector::ShadowRulePass,
                | {
                    let scope_sheets = scoped_sheets
                        .get(&scope_root)
                        .map_or(&[][..], Vec::as_slice);
                    let mut inputs =
                        Vec::<style_resolve::element_rule_collector::RuleSetInput>::new();
                    for (sheet_index, &(sheet, origin)) in scope_sheets.iter().enumerate() {
                        if origin != CascadeOrigin::kAuthor
                            || !sheet.owner_media_conditions.iter().all(|condition| {
                                let query = CachedMediaQuerySet(
                                    &mut self.media_query_cache,
                                    condition,
                                    || ParseMediaQuerySet(condition),
                                );
                                evaluator.Eval(query.as_ref())
                            })
                        {
                            continue;
                        }
                        let key = (sheet.Identity(), sheet.Revision());
                        let (Some(typed), Some(rule_set)) = (
                            self.typed_sheets.get(&key),
                            self.translated_rule_sets.get(&key),
                        ) else {
                            continue;
                        };
                        if typed.contents.ParserContext().Mode() != DocumentParserMode(document) {
                            continue;
                        }
                        inputs.push(style_resolve::element_rule_collector::RuleSetInput {
                            sheet_index,
                            rule_set: rule_set.clone(),
                            implicit_scope_trigger: ImplicitScopeTriggerForRuleSet(
                                document,
                                sheet,
                                rule_set,
                                scope_root,
                            ),
                        });
                    }
                    let collection =
                        style_resolve::element_rule_collector::CollectShadowRuleMatchesIntoWithPurpose(
                            &inputs,
                            document,
                            shadow_matching_index,
                            &mut self.selectors.borrow_mut(),
                            scope_root,
                            &pass,
                            Some(&container_runtime),
                            &mut cascade_result,
                    for_serialization,
                            Some(&self.rule_set_input_preparations),
                        );
                    ConsumeMatchedRuleCollection(
                        &mut self.translated_rule_shadow_stats,
                        scope_sheets,
                        inputs.len(),
                        Some(if matches!(pass, style_resolve::element_rule_collector::ShadowRulePass::ElementScope(_)) {
                            document.TreeScopeRoot(shadow_matching_index)
                        } else {
                            scope_root
                        }),
                        collection,
                        &mut direct_rules,
                    &mut serialization_declarations,
                    );
                };

                // cpp: style_resolver.cc:715-802,862-879,929-1031.
                if pseudo.is_none() {
                    if let Some(shadow_root) = document.ShadowRoot(index) {
                        collect_scope(
                            shadow_root,
                            style_resolve::element_rule_collector::ShadowRulePass::Host,
                        );
                    }
                }

                // cpp: style_resolver.cc:737-802. For a retained UA shadow
                // pseudo (notably ::placeholder), resolver selection starts
                // from its originating host while selector matching remains
                // on the internal pseudo element.
                let mut slot_scopes = Vec::new();
                let mut seen_slots = HashSet::new();
                let mut slot = document.AssignedSlot(index);
                while let Some(current) = slot {
                    if !seen_slots.insert(current) {
                        break;
                    }
                    slot_scopes.push(document.TreeScopeRoot(current));
                    slot = document.AssignedSlot(current);
                }
                for scope_root in slot_scopes.into_iter().rev() {
                    collect_scope(
                        scope_root,
                        style_resolve::element_rule_collector::ShadowRulePass::Slotted,
                    );
                }

                if pseudo.is_none() {
                    let element_scope = document
                        .TreeScopeRoot(document.CorrespondingSVGElement(index).unwrap_or(index));
                    collect_scope(
                        element_scope,
                        style_resolve::element_rule_collector::ShadowRulePass::ElementScope(
                            document
                                .IsInShadowTree(index)
                                .then(|| current_part_names.clone())
                                .flatten(),
                        ),
                    );

                    for (scope_root, names) in part_rule_scopes.into_iter().flatten() {
                        collect_scope(
                            scope_root,
                            style_resolve::element_rule_collector::ShadowRulePass::Part(names),
                        );
                    }
                }

                if defer_author_until_after_slotted {
                    let inputs = &origin_inputs[CollectRulesOriginSlot(CascadeOrigin::kAuthor)
                        .expect("author origin has an input list")];
                    let collection =
                        style_resolve::element_rule_collector::CollectRuleMatchesIntoWithPurpose(
                            inputs,
                            document,
                            index,
                            &mut self.selectors.borrow_mut(),
                            CascadeOrigin::kAuthor,
                            &pseudo_request,
                            Some(&container_runtime),
                            &mut cascade_result,
                    for_serialization,
                            Some(&self.rule_set_input_preparations),
                        );
                    ConsumeMatchedRuleCollection(
                        &mut self.translated_rule_shadow_stats,
                        sheets,
                        inputs.len(),
                        Some(document.TreeScopeRoot(index)),
                        collection,
                        &mut direct_rules,
                        &mut serialization_declarations,
                    );
                }
            }
        }
        // Return the emptied buffers (their capacity, not their RuleSet
        // references) to the engine for the next request.
        for inputs in origin_inputs.iter_mut() {
            inputs.clear();
        }
        self.collect_rules_origin_inputs = origin_inputs;
        debug_assert!(
            for_serialization || pseudo.is_some(),
            "CollectRules is the generated-pseudo inventory path"
        );
        if direct_rules.len() > u16::MAX as usize {
            return Err(DocumentStyleError::CascadeIndexOverflow);
        }
        debug_assert_eq!(
            direct_rules.len(),
            cascade_result.GetMatchedProperties().len()
        );
        Ok(CollectedRules {
            rules: direct_rules,
            serialization_declarations,
        })
    }

    // Element::UpdatePseudoElement(kOverscrollAreaParent), source element.cc:
    // 5438-5441/11468-11472; pseudo_element.cc:374-396. This internal pseudo
    // has its own DOM element and UA sheet, independent of parent pseudo bits.
    pub(super) fn ResolveOverscrollAreaParentStyle(
        &mut self,
        document: &Document,
        pseudo: usize,
        area: usize,
        parent: Persistent<ComputedStyle>,
        media: &MediaValuesCachedData,
        environment: Option<&dyn EnvironmentVariableResolver>,
        rule_sets: &ResolverRuleSets,
        rule_collections: &Rc<
            crate::resolver::style_resolver::ScopedRuleCollectionCache,
        >,
        resolver_batch: &Rc<crate::resolver::style_resolver::CSSDefaultStyleSheets>,
        current_styles: &NodeComputedStyleMap,
        current_custom: &NodeCustomPropertiesMap,
    ) -> Result<Persistent<ComputedStyle>, DocumentStyleError> {
        let sheet =
            rule_sets
                .overscroll_user_agent
                .clone()
                .ok_or(DocumentStyleError::Unsupported(
                    "overscroll UA resource owner",
                ))?;
        let root = document
            .DocumentElement()
            .and_then(|root| current_styles.get(&root))
            .or_else(|| {
                document
                    .DocumentElement()
                    .and_then(|root| document.ResolvedStyleFor(root))
                    .map(|style| &style.computed_style_owner)
            })
            .cloned();
        let font_root = root
            .as_ref()
            .map_or(unsafe { &*parent.Get() }.SpecifiedFontSize(), |root| {
                unsafe { &*root.Get() }.SpecifiedFontSize()
            });
        let attribute_source = PersistentAttributeSource::new(
            document,
            area,
            document.Node(area).Namespace() == DOMNamespace::kHTML,
        );
        let attribute_state = AttributeResolutionState::new();
        let attributes = AttributeResolver::new(&attribute_source, &attribute_state, false);
        let environment_state = CascadeEnvironment::new(environment, media);
        let mut collaborators =
            crate::resolver::style_resolver::StyleResolverInputs::ordinary(
                font_root,
            );
        collaborators.pseudo_id = PseudoId::kPseudoIdOverscrollAreaParent;
        collaborators.originating_style = Some(parent.clone());
        collaborators.subject_node = Some(pseudo);
        collaborators.parent_custom_properties = current_custom
            .get(&area)
            .or_else(|| self.custom_properties.get(&area))
            .map(Rc::as_ref);
        collaborators.substitution_context = SubstitutionContext {
            environment: Some(&environment_state),
            attributes: Some(&attributes),
        };
        collaborators.pseudo_element_user_agent_rules = Some(sheet);
        collaborators.root_style = root;
        collaborators.rule_collections = Some(rule_collections.clone());
        collaborators.resolver_batch = Some(resolver_batch.clone());
        collaborators.declarations = Some(self.declarations.clone());
        collaborators.vtt_style_sheets = Some(self.vtt_style_sheets.clone());
        collaborators.property_registry = Some(&self.property_registry);
        collaborators.font_metrics = self.font_metrics.as_deref();
        collaborators.matched_properties_cache = Some(self.matched_properties_cache.clone());
        collaborators.selectors = Some(self.selectors.clone());
        collaborators.selector_backend = Some(
            self.selectors
                .borrow_mut()
                .BindDocument(document),
        );
        collaborators.interaction = self.selectors.borrow().interaction;
        collaborators.color_scheme_settings = self.color_scheme_settings;
        collaborators.system_colors = self.system_colors;
        let output =crate::resolver::style_resolver::StyleResolver::ResolveStyleBuilderForElement(
            crate::resolver::style_resolver::BaseStyleInputs {
                matching:
                    crate::resolver::style_resolver::RuleMatchingInputs {
                        document,
                        element_index: pseudo,
                        media,
                        html_user_agent_rules: rule_sets.html_user_agent.clone(),
                        svg_user_agent_rules: rule_sets.svg_user_agent.clone(),
                        mathml_user_agent_rules: rule_sets.mathml_user_agent.clone(),
                        author_rule_sets: rule_sets.author.clone(),
                    },
                parent: Some(parent),
                collaborators,
            },
        )
        .map_err(|_| DocumentStyleError::Unsupported("overscroll pseudo style resolver"))?;
        self.text_link_colors.Merge(&output.metrics);
        let mut builder = output.style;
        environment_state.ApplyState(&mut builder);
        attribute_state.ApplyState(&mut builder);
        self.ResolveFontFeatureValues(&mut builder);
        Ok(Persistent::from_ptr(builder.TakeStyle().cast_mut()))
    }

    pub(super) fn ResolvePseudoStyle(
        &mut self,
        document: &Document,
        index: usize,
        kind: PseudoStyleKind,
        originating: &ResolvedNodeStyle,
        originating_custom: &Rc<CustomProperties>,
        variable_dependencies: &mut Option<RetainedVariableDependencies>,
        _initial: &ComputedStyle,
        root: f32,
        media: &MediaValuesCachedData,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
        rules: &CollectedRules,
        function_registry: Option<&crate::parsed_style_sheet::ScopedFunctionRuleMap>,
        has_layout_context: bool,
        has_nested_marker: bool,
        production_rule_sets: Option<&ResolverRuleSets>,
        rule_collections: &Rc<
            crate::resolver::style_resolver::ScopedRuleCollectionCache,
        >,
        resolver_batch: &Rc<crate::resolver::style_resolver::CSSDefaultStyleSheets>,
        current_styles: &NodeComputedStyleMap,
        current_custom: &NodeCustomPropertiesMap,
        root_style: Option<&ComputedStyle>,
    ) -> Result<Option<ResolvedPseudoOutput>, DocumentStyleError> {
        let mut trace = browser_tracing::span("style_resolve", "StyleEngine.ResolvePseudoStyle");
        trace.set("node_id", document.Node(index).Id() as f64);
        trace.set("pseudo", kind.Id().value() as f64);
        trace.set("rules", rules.rules.len() as f64);
        let node = document.Node(index);
        let parent = unsafe { &*originating.computed_style_owner.Get() };
        // Element::CanGeneratePseudoElement (element.cc:11505-11530): the
        // document element is scrolled by the viewport, never a scroll
        // container itself, so its ::scroll-marker-group follows only the
        // scroll-marker-group property (its box is a child of the root box).
        let can_generate = match kind {
            PseudoStyleKind::Placeholder => true,
            PseudoStyleKind::ScrollMarkerGroupBefore | PseudoStyleKind::ScrollMarkerGroupAfter
                if document.DocumentElement() == Some(index) =>
            {
                parent.Display() != EDisplay::kNone
                    && !parent.IsEnsuredInDisplayNone()
                    && if kind == PseudoStyleKind::ScrollMarkerGroupBefore {
                        parent.HasScrollMarkerGroupBefore()
                    } else {
                        parent.HasScrollMarkerGroupAfter()
                    }
            }
            _ => parent.CanGeneratePseudoElement(kind.Id()),
        };
        if !has_layout_context || !can_generate {
            return Ok(None);
        }
        if kind == PseudoStyleKind::Placeholder
            && !(node.IsHTMLElement("input") || node.IsHTMLElement("textarea"))
        {
            return Ok(None);
        }
        // cpp: PseudoElement::CanGeneratePseudoElement(kPseudoIdMarker) and
        // AttachLayoutTree. A marker request is matched against its
        // originating element, but it only owns a layout object when that
        // element's final computed display is a list-item display.
        if kind == PseudoStyleKind::Marker && !parent.IsDisplayListItem() {
            return Ok(None);
        }
        // A ::scroll-marker-group exists whenever its originating element can
        // generate one, matched rules or not (CanGeneratePseudoElement reads
        // the scroll-marker-group property, not the matched pseudo bits).
        if rules.rules.is_empty() && !kind.IsScrollMarkerGroup() {
            return Ok(None);
        }
        // Replaced elements have no ::before/::after child layout tree.
        if matches!(kind, PseudoStyleKind::Before | PseudoStyleKind::After)
            && [
                "input", "textarea", "img", "iframe", "video", "audio", "canvas", "select",
            ]
            .iter()
            .any(|name| node.IsHTMLElement(name))
        {
            self.diagnostics.push(DocumentStyleError::Unsupported(
                "generated pseudo on replaced/form element",
            ));
            return Ok(None);
        }
        // cpp: StyleResolver::StyleForPseudoElement. Generated pseudos use the
        // same RuleSet collector, cascade and matched-properties cache as the
        // originating element.
        if !rules.rules.iter().all(|rule| rule.transferred.is_some()) {
            return Err(DocumentStyleError::Unsupported(
                "production-pseudo-rule-owner",
            ));
        }
        let rule_sets = production_rule_sets.ok_or(DocumentStyleError::Unsupported(
            "production-pseudo-rule-set-bundle",
        ))?;
        self.translated_rule_shadow_stats
            .translated_style_resolver_attempts += 1;
        self.translated_rule_shadow_stats
            .translated_style_cascade_pseudo_attempts += 1;
        trace.set("resolved", 1.0);
        trace.set(
            "parent_custom_properties",
            originating_custom.values.len() as f64,
        );
        // Declared before every resolver input so it is dropped after them:
        // its span, opened once the result is ready, covers their teardown.
        let mut inputs_drop = DeferredSpan::default();
        let setup_trace = browser_tracing::span("style_resolve", "StyleEngine.PseudoStyleSetup");
        let resolver_environment = CascadeEnvironment::new(environment_variables, media);
        let resolver_attribute_source = PersistentAttributeSource::new(document, index, true);
        let resolver_attribute_state = AttributeResolutionState::new();
        let resolver_attributes =
            AttributeResolver::new(&resolver_attribute_source, &resolver_attribute_state, false);
        let resolver_substitution = SubstitutionContext {
            environment: Some(&resolver_environment),
            attributes: Some(&resolver_attributes),
        };
        let resolver_images = crate::resolver::element_style_resources::ElementStyleResources::new(document, index);
        let parent_handle = originating.computed_style_owner.clone();
        let root_handle = root_style
            .map(|style| Persistent::from_ptr(style as *const ComputedStyle as *mut ComputedStyle));
        let container_runtime =
            crate::container_query_evaluator::ContainerQueryEvaluator {
                document,
                media,
                states: &self.container_states,
                snapped_dependencies: None,
                stored_custom: &self.custom_properties,
                current_styles: Some(current_styles),
                current_custom: Some(current_custom),
                environment: environment_variables,
                registered: Some(&self.property_registry),
            };
        let selector_backend = self
            .selectors
            .borrow_mut()
            .BindDocument(document);
        let mut collaborators =
            crate::resolver::style_resolver::StyleResolverInputs::ordinary(
                root,
            );
        collaborators.rule_collections = Some(rule_collections.clone());
        collaborators.resolver_batch = Some(resolver_batch.clone());
        collaborators.declarations = Some(self.declarations.clone());
        collaborators.vtt_style_sheets = Some(self.vtt_style_sheets.clone());
        collaborators.html_quirks_user_agent_rules = rule_sets.html_quirks_user_agent.clone();
        collaborators.forced_colors_user_agent_rules = rule_sets.forced_colors_user_agent.clone();
        collaborators.pseudo_element_user_agent_rules = rule_sets.marker_user_agent.clone();
        collaborators.fullscreen_user_agent_rules = rule_sets.fullscreen_user_agent.clone();
        collaborators.root_style = root_handle;
        collaborators.color_scheme_settings = self.color_scheme_settings;
        collaborators.system_colors = self.system_colors;
        collaborators.text_link_text_color = self.text_link_colors.text_link_text_color;
        collaborators.link_color = self.text_link_colors.link_color;
        collaborators.visited_link_color = self.text_link_colors.visited_link_color;
        collaborators.active_link_color = self.text_link_colors.active_link_color;
        collaborators.pseudo_id = kind.StylingId();
        collaborators.originating_pseudo_id = match kind {
            PseudoStyleKind::BeforeMarker => PseudoId::kPseudoIdBefore,
            PseudoStyleKind::AfterMarker => PseudoId::kPseudoIdAfter,
            _ => PseudoId::kPseudoIdNone,
        };
        collaborators.originating_style = Some(parent_handle.clone());
        collaborators.subject_node = Some(index);
        let animation_subject = match kind {
            PseudoStyleKind::BeforeMarker | PseudoStyleKind::AfterMarker => {
                let parent_kind = if kind == PseudoStyleKind::BeforeMarker {
                    PseudoId::kPseudoIdBefore
                } else {
                    PseudoId::kPseudoIdAfter
                };
                document
                    .GeneratedPseudoElement(index, parent_kind)
                    .and_then(|parent| {
                        document.GeneratedPseudoElement(parent, PseudoId::kPseudoIdMarker)
                    })
            }
            _ => document.GeneratedPseudoElement(index, kind.Id()),
        };
        collaborators.animation_subject_node = animation_subject;
        collaborators.container_runtime = Some(&container_runtime);
        collaborators.parent_custom_properties = Some(originating_custom.as_ref());
        collaborators.substitution_context = resolver_substitution;
        collaborators.image_resolver = Some(&resolver_images);
        collaborators.property_registry = Some(&self.property_registry);
        collaborators.function_registry = function_registry;
        collaborators.font_metrics = self.font_metrics.as_deref();
        let mut interpolation_trace =
            browser_tracing::span("style_resolve", "StyleEngine.PseudoStyleInterpolations");
        let animation_samples =
            animation_subject.map(|subject| document.AnimationStyles(document.Node(subject).Id()));
        interpolation_trace.set(
            "animation_effects",
            animation_samples.map_or(0, |samples| samples.len()) as f64,
        );
        let animation_interpolations = match animation_samples {
            Some(samples) if !samples.is_empty() => Some(
                crate::resolver::document_cascade::ParseAnimationInterpolations(
                    samples,
                    DocumentParserMode(document),
                )
                .map_err(|_| DocumentStyleError::Unsupported("pseudo-animation-sample-parse"))?,
            ),
            _ => None,
        };
        let transition_samples =
            animation_subject.map(|subject| document.TransitionStyles(document.Node(subject).Id()));
        let transition_interpolations = match transition_samples {
            Some(samples) if !samples.is_empty() => Some(
                crate::resolver::document_cascade::ParseTransitionInterpolations(
                    samples,
                    DocumentParserMode(document),
                )
                .map_err(|_| DocumentStyleError::Unsupported("pseudo-transition-sample-parse"))?,
            ),
            _ => None,
        };
        interpolation_trace.set(
            "transition_effects",
            transition_samples.map_or(0, |samples| samples.len()) as f64,
        );
        drop(interpolation_trace);
        collaborators.animations = animation_interpolations.as_ref();
        collaborators.transitions = transition_interpolations.as_ref();
        collaborators.matched_properties_cache = Some(self.matched_properties_cache.clone());
        collaborators.selectors = Some(self.selectors.clone());
        collaborators.selector_backend = Some(selector_backend);
        collaborators.interaction = self.selectors.borrow().interaction;
        drop(setup_trace);
        // Covers building the request, the translated resolver (whose own
        // StyleResolver.ResolveElement span nests here) and the return of its
        // output, so the parent span's remaining self time is attributable.
        let resolver_trace =
            browser_tracing::span("style_resolve", "StyleEngine.PseudoStyleResolver");
        let resolved = crate::resolver::style_resolver::StyleResolver::ResolveStyleBuilderForElement(
            crate::resolver::style_resolver::BaseStyleInputs {
                matching:
                    crate::resolver::style_resolver::RuleMatchingInputs {
                        document,
                        element_index: index,
                        media,
                        html_user_agent_rules: rule_sets.html_user_agent.clone(),
                        svg_user_agent_rules: rule_sets.svg_user_agent.clone(),
                        mathml_user_agent_rules: rule_sets.mathml_user_agent.clone(),
                        author_rule_sets: rule_sets.author.clone(),
                    },
                parent: Some(parent_handle),
                collaborators,
            },
        );
        drop(resolver_trace);
        let result = match resolved {
            Ok(output) => {
                let mut take_trace =
                    browser_tracing::span("style_resolve", "StyleEngine.PseudoStyleTakeStyle");
                let metrics = &output.metrics;
                self.text_link_colors.Merge(metrics);
                self.translated_rule_shadow_stats.translated_collector_calls +=
                    metrics.collector_calls;
                self.translated_rule_shadow_stats.candidates_considered +=
                    metrics.candidates_considered;
                self.translated_rule_shadow_stats.selector_matches += metrics.selector_matches;
                self.translated_rule_shadow_stats
                    .translated_property_sets_transferred += metrics.transferred_property_sets;
                self.translated_rule_shadow_stats
                    .translated_property_sets_consumed += metrics.transferred_property_sets;
                self.translated_rule_shadow_stats.typed_declarations_used +=
                    metrics.transferred_property_sets;
                self.translated_rule_shadow_stats
                    .translated_style_resolver_applied += 1;
                self.translated_rule_shadow_stats
                    .translated_style_cascade_pseudo_applied += 1;
                take_trace.set("custom_properties", output.custom_properties.values.len() as f64);
                take_trace.set(
                    "shares_parent_custom_properties",
                    Rc::ptr_eq(&output.custom_properties, originating_custom) as u8 as f64,
                );
                take_trace.set(
                    "referenced_custom_properties",
                    output.referenced_custom_properties.len() as f64,
                );
                let mut builder = output.style;
                resolver_environment.ApplyState(&mut builder);
                resolver_attribute_state.ApplyState(&mut builder);
                if has_nested_marker {
                    builder.SetPseudoElementStyles(
                        PseudoIdFlags::from_list(&[PseudoId::kPseudoIdMarker]).Bits(),
                    );
                }
                if matches!(
                    kind,
                    PseudoStyleKind::Marker
                        | PseudoStyleKind::BeforeMarker
                        | PseudoStyleKind::AfterMarker
                ) && parent.Display() != EDisplay::kInlineListItem
                    && parent.ListStylePosition() == style_values::EListStylePosition::kOutside
                {
                    // cpp: StyleAdjuster::AdjustStyleForMarker.
                    builder.SetDisplay(EDisplay::kInlineBlock);
                    builder.SetWhiteSpace(EWhiteSpace::kPre);
                }
                self.ResolveFontFeatureValues(&mut builder);
                let mut style = Persistent::from_ptr(builder.TakeStyle() as *mut ComputedStyle);
                let computed_style = unsafe { &*style.Get() };
                if computed_style.HasVariableDeclaration() || computed_style.HasVariableReference()
                {
                    MergePseudoVariableDependencies(
                        variable_dependencies,
                        output.variable_dependencies_complete,
                        &output.referenced_custom_properties,
                    );
                }
                drop(take_trace);
                if !has_nested_marker && !kind.IsNestedMarker() {
                    let mut reuse_trace = browser_tracing::span(
                        "style_resolve",
                        "StyleEngine.PseudoStyleReuseCached",
                    );
                    if let Some(old) = document.ResolvedStyleFor(index) {
                        let cached = unsafe { &*old.computed_style_owner.Get() }
                            .GetCachedPseudoElementStyleWithoutArgument(kind.StylingId());
                        reuse_trace.set("had_cached", (!cached.is_null()) as u8 as f64);
                        // cpp: ComputedStyle::operator== (computed_style.h:933-936)
                        // after the identity check every Blink comparison of
                        // style pointers performs first (base::ValuesEquivalent).
                        if unsafe { cached.as_ref() }.is_some_and(|old| {
                            std::ptr::eq(old, computed_style)
                                || (old == computed_style
                                    && old.HasAttrFunction() == computed_style.HasAttrFunction())
                        }) {
                            reuse_trace.set("reused", 1.0);
                            style = Persistent::from_ptr(cached as *mut ComputedStyle);
                        }
                    }
                }
                let computed_style = unsafe { &*style.Get() };
                {
                    let _cache_trace = browser_tracing::span(
                        "style_resolve",
                        "StyleEngine.PseudoStyleAddCached",
                    );
                    parent.AddCachedPseudoElementStyle(
                        style.Get(),
                        kind.StylingId(),
                        &foundation::g_null_atom,
                    );
                }
                // PseudoElementLayoutObjectIsNeeded (pseudo_element.cc:
                // 826-870): a ::scroll-marker needs a box only when its
                // content is not normal; a ::scroll-marker-group whenever it
                // is displayed.
                let needs_layout_object = !(computed_style.Display() == EDisplay::kNone
                    || (kind == PseudoStyleKind::ScrollMarker
                        && computed_style.ContentBehavesAsNormal())
                    || (matches!(kind, PseudoStyleKind::Before | PseudoStyleKind::After)
                        && computed_style.ContentPreventsBoxGeneration())
                    || (matches!(
                        kind,
                        PseudoStyleKind::Marker
                            | PseudoStyleKind::BeforeMarker
                            | PseudoStyleKind::AfterMarker
                    ) && computed_style.ContentPreventsBoxGeneration()));
                let value = if needs_layout_object {
                    let _project_trace = browser_tracing::span(
                        "style_resolve",
                        "StyleEngine.PseudoStyleProject",
                    );
                    Some(ResolvedPseudoOutput {
                        pseudo: Self::ProjectPseudoElement(style)?,
                        custom_properties: output.custom_properties,
                    })
                } else {
                    let _drop_trace = browser_tracing::span(
                        "style_resolve",
                        "StyleEngine.PseudoStyleDropOutput",
                    );
                    drop(style);
                    drop(output.custom_properties);
                    None
                };
                {
                    let _drop_trace = browser_tracing::span(
                        "style_resolve",
                        "StyleEngine.PseudoStyleDropOutput",
                    );
                    drop(builder);
                    drop(output.matched_signatures);
                    drop(output.referenced_custom_properties);
                    drop(output.local_custom_properties);
                }
                Ok(value)
            }
            Err(failures) => {
                self.translated_rule_shadow_stats
                    .translated_style_resolver_failures += 1;
                self.translated_rule_shadow_stats
                    .translated_style_cascade_pseudo_failures += 1;
                if {
                    static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                    *ENV_SWITCH
                        .get_or_init(|| std::env::var_os("RECHROM_DEBUG_STYLE_RESOLVER").is_some())
                } {
                    eprintln!(
                        "translated pseudo StyleResolver failure node={index} pseudo={kind:?}: {failures:?}"
                    );
                }
                Err(DocumentStyleError::Unsupported(
                    "production-pseudo-style-resolver",
                ))
            }
        };
        // The resolver inputs above (environment, attribute and image
        // sources, container evaluator, parsed interpolations) are dropped
        // when this returns, inside this span.
        inputs_drop.Begin("style_resolve", "StyleEngine.PseudoStyleDropInputs");
        result
    }

    pub(super) fn ResolveNestedMarkerStyle(
        &mut self,
        document: &Document,
        index: usize,
        kind: PseudoStyleKind,
        originating: &PseudoElement,
        originating_custom: &Rc<CustomProperties>,
        variable_dependencies: &mut Option<RetainedVariableDependencies>,
        _old_marker: Option<&PseudoElement>,
        initial: &ComputedStyle,
        root: f32,
        media: &MediaValuesCachedData,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
        rules: &CollectedRules,
        function_registry: Option<&crate::parsed_style_sheet::ScopedFunctionRuleMap>,
        has_layout_context: bool,
        production_rule_sets: &ResolverRuleSets,
        rule_collections: &Rc<
            crate::resolver::style_resolver::ScopedRuleCollectionCache,
        >,
        resolver_batch: &Rc<crate::resolver::style_resolver::CSSDefaultStyleSheets>,
        current_styles: &NodeComputedStyleMap,
        current_custom: &NodeCustomPropertiesMap,
        root_style: Option<&ComputedStyle>,
    ) -> Result<Option<PseudoElement>, DocumentStyleError> {
        let mut trace =
            browser_tracing::span("style_resolve", "StyleEngine.ResolveNestedMarkerStyle");
        trace.set("node_id", document.Node(index).Id() as f64);
        trace.set("rules", rules.rules.len() as f64);
        let parent = unsafe { &*originating.computed_style_owner.Get() };
        if !has_layout_context
            || rules.rules.is_empty()
            || !parent.CanGeneratePseudoElement(PseudoId::kPseudoIdMarker)
        {
            return Ok(None);
        }
        let mut originating_style = ResolvedNodeStyle::default();
        originating_style.SetComputedStyleOwner(originating.computed_style_owner.clone());
        Ok(self
            .ResolvePseudoStyle(
                document,
                index,
                kind,
                &originating_style,
                originating_custom,
                variable_dependencies,
                initial,
                root,
                media,
                environment_variables,
                rules,
                function_registry,
                true,
                false,
                Some(production_rule_sets),
                rule_collections,
                resolver_batch,
                current_styles,
                current_custom,
                root_style,
            )?
            .map(|output| output.pseudo))
    }

    pub(super) fn ProjectPseudoElement(
        style: Persistent<ComputedStyle>,
    ) -> Result<PseudoElement, DocumentStyleError> {
        let computed_style = unsafe { &*style.Get() };
        // DOM/Layout consumes a projection of computed style ContentData; the computed style
        // content chain remains the computed value and cache-owned source.
        let mut text = String::new();
        let mut projected_content = Vec::new();
        let mut content = computed_style.GetContentData();
        while let Some(data) = content {
            let data_ref = unsafe { &*data };
            if data_ref.IsText() {
                let value = unsafe { &*(data as *const TextContentData) }
                    .GetText()
                    .Utf8();
                text.push_str(&value);
                projected_content.push(PseudoContent::Text(value));
            } else if data_ref.IsImage() {
                let style_image = unsafe { &*(data as *const ImageContentData) }.GetImage();
                let image = style_image;
                if let Some(image) = unsafe { image.as_ref() }.and_then(FetchedImage) {
                    let respect_orientation = computed_style.ImageOrientation();
                    let (natural_width, natural_height) = image
                        .NaturalSize(respect_orientation)
                        .map_or((None, None), |(width, height)| (Some(width), Some(height)));
                    projected_content.push(PseudoContent::Image {
                        resource_id: image.ResourceId(),
                        shader: None,
                        natural_width,
                        natural_height,
                        resolution_scale: image.ResolutionScale(),
                        known_to_be_opaque: image.StyleImage().KnownToBeOpaque(computed_style),
                        style_image,
                    });
                } else if let Some(shader) = unsafe { image.as_ref() }.and_then(|image| {
                    layout_style_paint::style_paint_values::ComputeGeneratedImageShader(
                        computed_style,
                        image,
                    )
                }) {
                    projected_content.push(PseudoContent::Image {
                        resource_id: 0,
                        shader: Some(shader),
                        natural_width: None,
                        natural_height: None,
                        resolution_scale: 1.0,
                        known_to_be_opaque: false,
                        style_image,
                    });
                }
            }
            content = data_ref.Next();
        }
        let mut pseudo = PseudoElement {
            text,
            content: projected_content,
            display_contents: computed_style.Display() == EDisplay::kContents,
            ..Default::default()
        };
        pseudo.SetComputedStyleOwner(style);
        Ok(pseudo)
    }
}

impl DocumentStyleEngine {
    /// cpp: CustomScrollbar::GetScrollbarPseudoElementStyle
    /// (custom_scrollbar.cc:137-165) -> LayoutObject::
    /// GetUncachedPseudoElementStyle (layout_object.cc) -> Element::
    /// UncachedStyleForPseudoElement -> StyleResolver::StyleForPseudoElement
    /// with StyleRequest(pseudo_id, scrollbar, part, &source_style)
    /// (style_request.h). PaintLayerScrollableArea::UpdateScrollCornerStyle
    /// asks the same way for kPseudoIdScrollbarCorner without a scrollbar.
    ///
    /// Resolves one scrollbar part through the document's current RuleSets
    /// and StyleResolver, inheriting from the live source element's
    /// ComputedStyle. The result is uncached: it neither reads nor fills the
    /// element's pseudo-element style cache, and the caller hands it to the
    /// same scrollbar part. Runs after the style lifecycle (Document is
    /// style-clean), as Blink's call from LayoutBox::StyleDidChange /
    /// PaintLayerScrollableArea does inside the lifecycle.
    pub(super) fn ResolveUncachedScrollbarStyle(
        &mut self,
        document_owner: &mut Document,
        media: &MediaValuesCachedData,
        source_node: usize,
        pseudo_id: PseudoId,
        part: crate::scrollbar_style::ScrollbarStylePart,
        scrollbar: Option<crate::scrollbar_style::ScrollbarStyleState>,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        let mut trace =
            browser_tracing::span("style_resolve", "StyleEngine.ResolveScrollbarPartStyle");
        trace.set("pseudo", pseudo_id.value() as f64);
        self.EnsureAttached()?;
        if document_owner.RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        // LayoutObject::GetUncachedPseudoElementStyle asks the first Element
        // ancestor-or-self of the style source's node.
        let mut element = (source_node < document_owner.NodeCount()).then_some(source_node);
        while let Some(index) = element {
            if document_owner.Node(index).Type() == DOMNodeType::kElement {
                break;
            }
            element = document_owner.Node(index).Parent();
        }
        let Some(element) = element else {
            return Ok(None);
        };
        // The originating style is the live element's own owner, the one its
        // LayoutObject shares (layout_object->StyleRef()).
        let Some(source_style) = document_owner
            .ResolvedStyleFor(element)
            .map(|style| style.computed_style_owner.clone())
        else {
            return Ok(None);
        };
        // StyleEngine::UpdateActiveStyle has run in this lifecycle's style
        // update (custom_scrollbar.cc:143-152 updates it when not in recalc):
        // the retained active sheets, their RuleSets and the global inputs
        // are current for them.
        let Some(function_registry) = self
            .global_style_inputs
            .as_ref()
            .filter(|inputs| {
                Arc::ptr_eq(&inputs.sheets, &self.active_sheets) && inputs.media == *media
            })
            .map(|inputs| inputs.function_registry.clone())
        else {
            return Err(DocumentStyleError::Unsupported(
                "scrollbar style request before the style lifecycle",
            ));
        };
        let active = self.active_sheets.clone();
        let scopes = self.active_sheet_scopes.clone();
        let style = {
            let document = &*document_owner;
            let sheets = active
                .iter()
                .map(|(sheet, origin)| (sheet.as_ref(), *origin))
                .collect::<Vec<_>>();
            let rule_sets = self
                .ActiveResolverRuleSets(document, media, &sheets, &active, &scopes)
                .ok_or(DocumentStyleError::Unsupported("scrollbar-rule-set-bundle"))?;
            let rule_collections = self
                .retained_rule_collections
                .get_or_insert_with(|| {
                    Rc::new(crate::resolver::style_resolver::ScopedRuleCollectionCache::default())
                })
                .clone();
            let resolver_batch = self
                .retained_resolver_batch
                .get_or_insert_with(|| {
                    Rc::new(crate::resolver::style_resolver::CSSDefaultStyleSheets::ForMediaControls(
                        rule_sets.media_controls_user_agent.clone(),
                        rule_sets.forced_media_controls_user_agent.clone(),
                    ))
                })
                .clone();
            let root_style = document
                .DocumentElement()
                .and_then(|root| document.ResolvedStyleFor(root))
                .map(|style| style.computed_style_owner.clone());
            let root_font_size = root_style.as_ref().map_or_else(
                || unsafe { &*source_style.Get() }.GetFontDescription().ComputedSize(),
                |style| unsafe { &*style.Get() }.GetFontDescription().ComputedSize(),
            );
            let environment = CascadeEnvironment::new(None, media);
            let attribute_source = PersistentAttributeSource::new(
                document,
                element,
                document.Node(element).Namespace() == DOMNamespace::kHTML,
            );
            let attribute_state = AttributeResolutionState::new();
            let attributes = AttributeResolver::new(&attribute_source, &attribute_state, false);
            let images =
                crate::resolver::element_style_resources::ElementStyleResources::new(document, element);
            let container_runtime = crate::container_query_evaluator::ContainerQueryEvaluator {
                document,
                media,
                states: &self.container_states,
                snapped_dependencies: None,
                stored_custom: &self.custom_properties,
                current_styles: None,
                current_custom: None,
                environment: None,
                registered: Some(&self.property_registry),
            };
            let selector_backend = self.selectors.borrow_mut().BindDocument(document);
            let mut collaborators =
                crate::resolver::style_resolver::StyleResolverInputs::ordinary(root_font_size);
            collaborators.rule_collections = Some(rule_collections);
            collaborators.resolver_batch = Some(resolver_batch);
            collaborators.declarations = Some(self.declarations.clone());
            collaborators.vtt_style_sheets = Some(self.vtt_style_sheets.clone());
            collaborators.html_quirks_user_agent_rules = rule_sets.html_quirks_user_agent.clone();
            collaborators.forced_colors_user_agent_rules = rule_sets.forced_colors_user_agent.clone();
            collaborators.pseudo_element_user_agent_rules = rule_sets.marker_user_agent.clone();
            collaborators.fullscreen_user_agent_rules = rule_sets.fullscreen_user_agent.clone();
            collaborators.root_style = root_style;
            collaborators.color_scheme_settings = self.color_scheme_settings;
            collaborators.system_colors = self.system_colors;
            collaborators.text_link_text_color = self.text_link_colors.text_link_text_color;
            collaborators.link_color = self.text_link_colors.link_color;
            collaborators.visited_link_color = self.text_link_colors.visited_link_color;
            collaborators.active_link_color = self.text_link_colors.active_link_color;
            collaborators.pseudo_id = pseudo_id;
            collaborators.scrollbar = scrollbar.map(Rc::new);
            collaborators.scrollbar_part = part;
            collaborators.originating_style = Some(source_style.clone());
            collaborators.subject_node = Some(element);
            collaborators.container_runtime = Some(&container_runtime);
            collaborators.parent_custom_properties =
                self.custom_properties.get(&element).map(Rc::as_ref);
            collaborators.substitution_context = SubstitutionContext {
                environment: Some(&environment),
                attributes: Some(&attributes),
            };
            collaborators.image_resolver = Some(&images);
            collaborators.property_registry = Some(&self.property_registry);
            collaborators.function_registry = function_registry.first().map(Rc::as_ref);
            collaborators.font_metrics = self.font_metrics.as_deref();
            collaborators.matched_properties_cache = Some(self.matched_properties_cache.clone());
            collaborators.selectors = Some(self.selectors.clone());
            collaborators.selector_backend = Some(selector_backend);
            collaborators.interaction = self.selectors.borrow().interaction;
            let output = crate::resolver::style_resolver::StyleResolver::ResolveStyleBuilderForElement(
                crate::resolver::style_resolver::BaseStyleInputs {
                    matching: crate::resolver::style_resolver::RuleMatchingInputs {
                        document,
                        element_index: element,
                        media,
                        html_user_agent_rules: rule_sets.html_user_agent.clone(),
                        svg_user_agent_rules: rule_sets.svg_user_agent.clone(),
                        mathml_user_agent_rules: rule_sets.mathml_user_agent.clone(),
                        author_rule_sets: rule_sets.author.clone(),
                    },
                    parent: Some(source_style),
                    collaborators,
                },
            )
            .map_err(|_| DocumentStyleError::Unsupported("scrollbar-part-style-resolution"))?;
            self.text_link_colors.Merge(&output.metrics);
            // StyleResolverState::TakeStyle (style_resolver_state.cc:179-196): a
            // kForRenderer pseudo-element request no rule matched
            // (HadNoMatchedProperties, style_resolver.cc:1408-1412,1826-1830)
            // has no style, so the part gets no LayoutCustomScrollbarPart
            // (custom_scrollbar.cc:245-248).
            if output.metrics.had_no_matched_properties {
                trace.set("resolved", 0.0);
                return Ok(None);
            }
            let mut builder = output.style;
            environment.ApplyState(&mut builder);
            attribute_state.ApplyState(&mut builder);
            self.ResolveFontFeatureValues(&mut builder);
            Persistent::from_ptr(builder.TakeStyle().cast_mut())
        };
        // custom_scrollbar.cc:159-163.
        if scrollbar.is_some() && unsafe { &*style.Get() }.DependsOnFontMetrics() {
            document_owner.SetScrollbarPseudoElementStylesDependOnFontMetrics(element, true);
        }
        trace.set("resolved", 1.0);
        Ok(Some(style))
    }
}
