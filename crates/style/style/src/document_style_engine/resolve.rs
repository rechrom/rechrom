// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Per-element style resolution: rule collection, cascade environment,
//! pseudo-element and scrollbar styles (Blink StyleResolver,
//! ElementRuleCollector, StyleCascade).
#![allow(non_snake_case)]
use super::*;

// cpp: style_cascade.cc:2351-2390,2924-2930.  Environment lookup is supplied
// by the document host, while the style bits always belong to the current
// builder.  Keeping these per-cascade flags here prevents an environment owner
// from retaining or mutating a builder after the call returns.
pub(super) struct CascadeEnvironment<'a> {
    pub(super) upstream: Option<&'a dyn EnvironmentVariableResolver>,
    pub(super) has_env: Cell<bool>,
    pub(super) has_safe_area_bottom: Cell<bool>,
}

impl<'a> CascadeEnvironment<'a> {
    pub(super) fn new(upstream: Option<&'a dyn EnvironmentVariableResolver>) -> Self {
        Self {
            upstream,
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
    ) -> Option<Rc<crate::production_css_value::CSSVariableData>> {
        self.has_env.set(true);
        if name == &foundation::AtomicString::from_str("safe-area-inset-bottom") {
            self.has_safe_area_bottom.set(true);
        }
        self.upstream
            .and_then(|source| source.ResolveEnvironmentVariable(name, indices))
    }
    fn HasEnvironmentVariableReference(&self) -> bool {
        self.has_env.get()
    }
}

pub(super) struct CascadeAttributeState {
    pub(super) has_attr: Cell<bool>,
}

pub(super) struct DocumentURLImageResolver<'a> {
    pub(super) document: &'a Document,
    pub(super) originating_index: usize,
}

impl production_style_builder::URLImageResolver for DocumentURLImageResolver<'_> {
    fn SVGResourceScope(
        &self,
    ) -> Option<layout_style::style::reference_clip_path_operation::SvgClipResourceScope> {
        Some(self.document.SVGResourceScope(self.originating_index))
    }

    fn ResolveMaskSource(
        &self,
        value: &crate::production_css_value::CSSImageValue,
    ) -> Result<std::ptr::NonNull<StyleImage>, LonghandApplicationError> {
        use layout_style::style::style_mask_source_image::StyleMaskSourceImage;
        let local = value.url_data.unresolved_url.starts_with('#') || {
            let parsed = url::Url::parse(value.url_data.resolved_url.as_ref()).ok();
            let document = url::Url::parse(self.document.DocumentURL()).ok();
            match (parsed, document) {
                (Some(mut a), Some(mut b)) => {
                    a.set_fragment(None);
                    b.set_fragment(None);
                    a == b
                }
                _ => false,
            }
        };
        crate::resolver::element_style_resources::LoadMaskSourceBranch(
            local,
            || {
                let image = foundation::MakeGarbageCollected(StyleMaskSourceImage::Local(
                    value.url_data.clone(),
                    self.document.SVGResourceScope(self.originating_index),
                ));
                Ok(std::ptr::NonNull::new(image.cast()).unwrap())
            },
            || {
                let fetched = self.ResolveImage(value)?;
                let image = foundation::MakeGarbageCollected(StyleMaskSourceImage::Fetched(
                    value.url_data.clone(),
                    fetched.Image().as_ptr(),
                ));
                Ok(std::ptr::NonNull::new(image.cast()).unwrap())
            },
        )
    }

    fn ResolveImage(
        &self,
        value: &crate::production_css_value::CSSImageValue,
    ) -> Result<production_style_builder::FetchedImageBinding, LonghandApplicationError> {
        self.ResolveImageWithResolution(value, 0.0)
    }

    fn ResolveImageWithResolution(
        &self,
        value: &crate::production_css_value::CSSImageValue,
        override_resolution: f32,
    ) -> Result<production_style_builder::FetchedImageBinding, LonghandApplicationError> {
        let source = value.url_data.resolved_url.Utf8();
        let resource = self.document.ImageResourceFor(&source);
        let id = resource.map_or(0, |resource| resource.id);
        let natural_size = resource.map(|resource| {
            foundation::gfx::SizeF::new(
                (resource.natural_width * resource.resolution_scale) as f32,
                (resource.natural_height * resource.resolution_scale) as f32,
            )
        });
        let resource_resolution = resource.map_or(1.0, |resource| resource.resolution_scale as f32);
        let is_document_image =
            resource.is_some_and(|resource| self.document.ImageResourceIsDocument(resource.id));
        let fetched = foundation::MakeGarbageCollected(StyleFetchedImage::new(
            value.url_data.clone(),
            id,
            natural_size,
            resource_resolution,
            override_resolution,
            is_document_image,
            resource.map_or_else(Default::default, |resource| resource.orientation),
            resource.is_some_and(|resource| resource.is_cors_same_origin),
            self.document.ImageResourceFailedFor(&source),
            resource.is_some_and(|resource| resource.known_to_be_opaque),
        ));
        if let Some(content) = self.document.ImageResourceContentFor(&source) {
            unsafe { &mut *fetched }.SetResourceContent(content);
        }
        let image = std::ptr::NonNull::new(fetched.cast::<StyleImage>()).unwrap();
        if let Some(id) = std::num::NonZeroU64::new(id) {
            unsafe { production_style_builder::FetchedImageBinding::FromResource(id, image) }
        } else {
            unsafe { production_style_builder::FetchedImageBinding::FromUnpublished(image) }
        }
    }
}

impl CascadeAttributeState {
    pub(super) fn new() -> Self {
        Self {
            has_attr: Cell::new(false),
        }
    }
    pub(super) fn ApplyState(&self, builder: &mut ComputedStyleBuilder) {
        if self.has_attr.get() {
            builder.SetHasAttrFunction();
        }
    }
}

impl AttributeResolutionState for CascadeAttributeState {
    fn SetHasAttrFunction(&self) {
        self.has_attr.set(true);
    }
    fn HasAttrFunction(&self) -> bool {
        self.has_attr.get()
    }
}

pub(super) struct MatchedRule {
    /// DefaultPseudoElementStyle is admitted only for an actual pseudo style
    /// request; its defaults do not advertise author pseudos on the origin.
    pub(super) user_agent_pseudo_sheet: bool,
    pub(super) specificity: u32,
    pub(super) proximity: u32,
    pub(super) rule_identity: crate::resolver::production_style_resolver::ProductionRuleIdentity,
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

pub(super) fn ConsumeProductionRuleCollection(
    stats: &mut TranslatedRuleShadowStats,
    sheets: &[(&CSSStyleSheet, CascadeOrigin)],
    rule_sets_consulted: usize,
    _tree_scope_root: Option<usize>,
    collection: crate::production_rule_matching::ProductionRuleMatchCollection,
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
            rule_identity: crate::resolver::production_style_resolver::ProductionRuleIdentity {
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
    pub(super) const DIRECT: [Self; 5] = [
        Self::Before,
        Self::After,
        Self::FirstLetter,
        Self::Placeholder,
        Self::Marker,
    ];
    pub(super) const MATCH_TARGETS: [Self; 7] = [
        Self::Before,
        Self::After,
        Self::FirstLetter,
        Self::Placeholder,
        Self::Marker,
        Self::BeforeMarker,
        Self::AfterMarker,
    ];
    pub(super) fn Id(self) -> PseudoId {
        match self {
            Self::Before => PseudoId::kPseudoIdBefore,
            Self::After => PseudoId::kPseudoIdAfter,
            Self::FirstLetter => PseudoId::kPseudoIdFirstLetter,
            Self::Placeholder => PseudoId::kPseudoIdPlaceholder,
            Self::Marker => PseudoId::kPseudoIdMarker,
            Self::BeforeMarker | Self::AfterMarker => PseudoId::kPseudoIdMarker,
        }
    }

    pub(super) fn IsNestedMarker(self) -> bool {
        matches!(self, Self::BeforeMarker | Self::AfterMarker)
    }
}

/// Document-lifetime dependency state written by translated
/// StyleResolver::ResolveStyle. Blink stores the unit bits on Document /
/// StyleEngine and positional flags on the affected parent nodes. Rechrom's
/// invalidation index is deliberately broader, but retaining the exact writes
/// here prevents the production backend from discarding those source side
/// effects and keeps the owner behind DocumentStyleEngine.
#[derive(Default)]
pub(super) struct ResolverDependencyState {
    pub(super) uses_root_relative_units: bool,
    pub(super) uses_glyph_relative_units: bool,
    pub(super) uses_line_height_units: bool,
    pub(super) viewport_unit_flags: u32,
    pub(super) uses_tree_counting_functions: bool,
    pub(super) forward_positional_parents: HashSet<usize>,
    pub(super) backward_positional_parents: HashSet<usize>,
    pub(super) text_link_text_color: Option<foundation::Color>,
    pub(super) link_color: Option<foundation::Color>,
    pub(super) visited_link_color: Option<foundation::Color>,
    pub(super) active_link_color: Option<foundation::Color>,
}

impl ResolverDependencyState {
    pub(super) fn Clear(&mut self) {
        self.uses_root_relative_units = false;
        self.uses_glyph_relative_units = false;
        self.uses_line_height_units = false;
        self.viewport_unit_flags = 0;
        self.uses_tree_counting_functions = false;
        self.forward_positional_parents.clear();
        self.backward_positional_parents.clear();
        self.text_link_text_color = None;
        self.link_color = None;
        self.visited_link_color = None;
        self.active_link_color = None;
    }
    pub(super) fn Merge(
        &mut self,
        metrics: &crate::resolver::production_style_resolver::ProductionBaseStyleMetrics,
    ) {
        self.uses_root_relative_units |= metrics.uses_root_relative_units;
        self.uses_glyph_relative_units |= metrics.uses_glyph_relative_units;
        self.uses_line_height_units |= metrics.uses_line_height_units;
        self.viewport_unit_flags |= metrics.viewport_unit_flags;
        self.uses_tree_counting_functions |= metrics.uses_tree_counting_functions;
        self.forward_positional_parents
            .extend(metrics.forward_positional_parents.iter().copied());
        self.backward_positional_parents
            .extend(metrics.backward_positional_parents.iter().copied());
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
            crate::production_css_value::NamedColor(identifier.0)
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
    // cpp: Document::body() (document.cc): the parser's body is a child of the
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
    context: &crate::resolver::production_container_runtime::ProductionContainerRuntime<'_>,
) -> Result<Arc<layout_style::css::svg_length_value::SVGMarkerLengthValues>, DocumentStyleError> {
    use style_parser::svg_length_parser::SVGLengthInput;
    let inputs = document.Node(node).SVGMarkerLengthInputs();
    if !inputs.HasUnparsed() {
        return Ok(inputs.Fallback());
    }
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
    let attribute_state = CascadeAttributeState::new();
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
                Err(crate::resolver::production_style_builder::custom_properties::VariableResolutionError::Unsupported(operation))=>
                    return Err(DocumentStyleError::Unsupported(operation)),
                Err(_)=>value.Unresolved(),
            },
        })
    };
    Ok(Arc::new(
        layout_style::css::svg_length_value::SVGMarkerLengthValues {
            width: resolve(&inputs.width)?,
            height: resolve(&inputs.height)?,
            ref_x: resolve(&inputs.ref_x)?,
            ref_y: resolve(&inputs.ref_y)?,
        },
    ))
}

// SVGResources::GetClient + LayoutSVGResourcePaintServer::ApplyShader own this
// dependency in Chromium.  Rechrom's StyleEngine freezes the same local
// resource result into its existing typed paint payload.  Scan URI consumers
// after the cascade so a changed <stop> also refreshes unchanged referencing
// shapes, matching SVGGradientElement::InvalidateDependentGradients.
pub(super) fn ResolveSVGPaintServers(
    document: &Document,
    resident_svg_styles: &HashSet<usize>,
    changed_style_nodes: &HashSet<usize>,
    containers: &crate::resolver::production_container_runtime::ProductionContainerRuntime<'_>,
    stats: &mut StyleUpdateStats,
    impact: &mut StyleUpdateImpact,
) -> Result<Vec<(usize, ResolvedStyleResources)>, DocumentStyleError> {
    let mut trace = browser_tracing::span("style_resolve", "StyleEngine.ResolveSVGPaintServers");
    let snapshot = resident_svg_styles
        .iter()
        .filter_map(|node| document.ResolvedStyleFor(*node).map(|style| (*node, style)))
        .collect::<crate::svg_paint_server::PendingStyles<'_>>();
    let mut updates = Vec::new();
    let mut svg_nodes = 0;
    let mut clients = 0;
    // SVGResources clients own live ComputedStyles. Ordinary style recalc has
    // already installed each new owner on its element; this exceptional pass
    // only refreshes resource-derived paint data for those residents and for
    // unchanged clients of a changed resource.
    for node in resident_svg_styles.iter().copied() {
        // cpp: LayoutSVGShape/Inline/Text/TransformableContainer::StyleDidChange
        // -> SVGResources::UpdatePaints. HTML's inherited fill/stroke remains
        // canonical CSS, but it has no SVG paint-server client of its own.
        if document.Node(node).Namespace() != DOMNamespace::kSVG {
            continue;
        }
        svg_nodes += 1;
        let Some(current) = snapshot.get(&node).copied() else {
            continue;
        };
        let computed_style = unsafe { current.computed_style_owner.Get().as_ref() };
        let fill_reference = computed_style
            .filter(|style| style.FillPaint().HasUrl())
            .map(|style| style.FillPaint().GetUrl().Utf8());
        let stroke_reference = computed_style
            .filter(|style| style.StrokePaint().HasUrl())
            .map(|style| style.StrokePaint().GetUrl().Utf8());
        let marker_url =
            |resource: *mut layout_style::style::style_svg_resource::StyleSVGResource| {
                unsafe { resource.as_ref() }
                    .map(|resource| resource.Url().Utf8())
                    .filter(|url| !url.is_empty())
            };
        let marker_start = computed_style.and_then(|style| marker_url(style.MarkerStartResource()));
        let marker_mid = computed_style.and_then(|style| marker_url(style.MarkerMidResource()));
        let marker_end = computed_style.and_then(|style| marker_url(style.MarkerEndResource()));
        let pattern_definition = document.Node(node).IsElement("pattern", DOMNamespace::kSVG);
        let pattern_content_target = pattern_definition
            .then(|| crate::svg_paint_server::PatternContentTarget(document, &snapshot, node))
            .flatten();
        let mask_definition = document.Node(node).IsElement("mask", DOMNamespace::kSVG);
        let marker_definition = document.Node(node).IsElement("marker", DOMNamespace::kSVG);
        let resolved_marker_lengths = if marker_definition {
            Some(ResolveSVGMarkerLengthValues(document, node, containers)?)
        } else {
            None
        };
        let length_container_sizes = marker_definition.then(|| {
            use layout_style::css::css_primitive_value::UnitType::*;
            let values = resolved_marker_lengths
                .as_ref()
                .expect("resolved SVG animated lengths");
            let horizontal = computed_style
                .expect("retained SVG style")
                .IsHorizontalWritingMode();
            let both = values.UsesUnit(kContainerMin) || values.UsesUnit(kContainerMax);
            let width = both
                || values.UsesUnit(kContainerWidth)
                || values.UsesUnit(if horizontal {
                    kContainerInlineSize
                } else {
                    kContainerBlockSize
                });
            let height = both
                || values.UsesUnit(kContainerHeight)
                || values.UsesUnit(if horizontal {
                    kContainerBlockSize
                } else {
                    kContainerInlineSize
                });
            let parent = containers.FlatTreeParentElement(node);
            layout_style::css::css_to_length_conversion_data::ContainerSizes::PreCached(
                parent
                    .filter(|_| width)
                    .and_then(|parent| containers.ContainerUnitSizeForAxis(parent, true)),
                parent
                    .filter(|_| height)
                    .and_then(|parent| containers.ContainerUnitSizeForAxis(parent, false)),
            )
        });
        if !pattern_definition
            && !marker_definition
            && !mask_definition
            && fill_reference.is_none()
            && stroke_reference.is_none()
            && marker_start.is_none()
            && marker_mid.is_none()
            && marker_end.is_none()
        {
            continue;
        }
        clients += 1;
        let fill_opacity = computed_style.map_or(1.0, |style| style.FillOpacity());
        let stroke_opacity = computed_style.map_or(1.0, |style| style.StrokeOpacity());
        let force_dark = computed_style.is_some_and(ComputedStyle::ForceDark);
        let fill = fill_reference.as_deref().and_then(|reference| {
            crate::svg_paint_server::Resolve(
                document,
                node,
                &snapshot,
                reference,
                fill_opacity,
                force_dark,
            )
        });
        let stroke = stroke_reference.as_deref().and_then(|reference| {
            crate::svg_paint_server::Resolve(
                document,
                node,
                &snapshot,
                reference,
                stroke_opacity,
                force_dark,
            )
        });
        // Marker placement and resource contents remain on native Layout
        // owners. Production Paint visits that same subtree; the old flattened
        // primitive list remains only a detached fixture compatibility payload.
        let markers = Vec::new();
        let mask_graph = mask_definition
            .then(|| crate::svg_paint_server::ResolveMaskDefinition(document, &snapshot, node));
        let current_resources = document.ResolvedStyleResourcesFor(node);
        if current_resources.svg_pattern_content_target == pattern_content_target
            && current_resources.svg_length_container_sizes == length_container_sizes
            && current_resources.svg_marker_resolved_lengths == resolved_marker_lengths
            && current_resources.svg_mask_resource == mask_graph
            && current_resources.svg_fill_server == fill
            && current_resources.svg_stroke_server == stroke
            && current_resources.svg_markers == markers
        {
            continue;
        }
        let mut updated = current_resources.clone();
        updated.svg_mask_resource = mask_graph;
        updated.svg_pattern_content_target = pattern_content_target;
        updated.svg_length_container_sizes = length_container_sizes;
        updated.svg_marker_resolved_lengths = resolved_marker_lengths;
        impact.layout |=
            current_resources.svg_marker_resolved_lengths != updated.svg_marker_resolved_lengths;
        impact.layout |= current_resources.svg_length_container_sizes != length_container_sizes;
        updated.svg_fill_server = fill;
        updated.svg_stroke_server = stroke;
        updated.svg_markers = markers;
        // Paint-server resolution is document resource state, not a second
        // ComputedStyle difference. Its client keeps the same style owner and
        // only its retained paint binding changes.
        impact.paint = true;
        updates.push((node, updated));
    }
    trace.set("arena_nodes", document.NodeCount() as f64);
    trace.set("svg_nodes", svg_nodes as f64);
    trace.set("clients", clients as f64);
    trace.set("updated", updates.len() as f64);
    drop(snapshot);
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

// text_utils.cc14-24: use original style before inherited child style exists.
pub(super) struct DateTimeTextMetrics<'a>(
    pub(super) Option<&'a dyn production_style_builder::FontMetricsResolver>,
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
        let direction = font_engine::plain_text_painter::PlainTextPainter::BaseDirection(text);
        match resolver.TextWidth(
            original.GetFontDescription(),
            text,
            direction,
            original.RtlOrdering() == foundation::EOrder::kVisual,
        ) {
            font_engine::FontCompute::Ready(width) => Ok(width),
            font_engine::FontCompute::Pending(_) => Err(E::FontPending),
            font_engine::FontCompute::Error(_) => Err(E::FontUnavailable),
        }
    }
}

impl DocumentStyleEngine {
    pub(super) fn ResolveUncachedScrollbarStyle<'a, D: StyleDocument + ?Sized>(
        &mut self,
        owner: &mut D,
        media: &MediaValuesCachedData,
        ua: impl Into<UserAgentStyleSheetInput<'a>>,
        source_node: usize,
        source_style: Persistent<ComputedStyle>,
        pseudo_id: PseudoId,
        part: crate::scrollbar_style::ScrollbarStylePart,
        scrollbar: Option<crate::scrollbar_style::ScrollbarStyleState>,
        page_active: bool,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        use crate::resolver::production_style_resolver::{
            ApplyBaseStyleBuilderForElement, ProductionBaseStyleCollaborators,
            ProductionBaseStyleInputs, ProductionResolverBatch, ProductionRuleCollectionCache,
            ProductionRuleMatchingInputs,
        };
        let document_owner = owner.DocumentForStyleMut();
        self.EnsureAttached()?;
        if document_owner.RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        // LayoutObject asks for the first Element ancestor or self. The caller
        // supplies the source LayoutObject's node, which can be a text node.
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
        let (active, scopes, _) = self.ActiveStyleSheetsForRequest(document_owner, ua.into());
        let document = &*document_owner;
        let active_changed = !Arc::ptr_eq(&active, &self.active_sheets)
            || self.translated_rule_set_environment.as_ref() != Some(media);
        if active_changed {
            // UpdateActiveStyle can run outside recalc while the previous RuleSets
            // are still needed by the pending style invalidation. Retain those
            // immutable owners until the normal update consumes the old/new pair.
            let mut retained = active.as_ref().clone();
            for old in self.active_sheets.iter() {
                if !retained.iter().any(|(sheet, origin)| {
                    *origin == old.1
                        && sheet.Identity() == old.0.Identity()
                        && sheet.Revision() == old.0.Revision()
                }) {
                    retained.push(old.clone());
                }
            }
            self.SynchronizeTypedSheets(document, &retained);
            self.SynchronizeTranslatedRuleSets(&retained, media);
        }
        let sheets = active
            .iter()
            .map(|(sheet, origin)| (sheet.as_ref(), *origin))
            .collect::<Vec<_>>();
        let rules = self
            .ProductionResolverRuleSets(document, media, &sheets, scopes.as_slice())
            .ok_or(DocumentStyleError::Unsupported(
                "production-scrollbar-rule-set-bundle",
            ))?;
        let function_rules = active
            .iter()
            .filter_map(|(sheet, _)| {
                self.translated_rule_sets
                    .get(&(sheet.Identity(), sheet.Revision()))
                    .cloned()
            })
            .collect::<Vec<_>>();
        let functions = crate::production_style_sheet::ProductionFunctionRegistry::FromRuleSets(
            &function_rules,
        );
        if active_changed {
            let registry_changed = self
                .property_registry
                .UpdateDeclaredProperties(&active, &DocumentMediaValues::new(document, media));
            let font_features_changed =
                self.SynchronizeFontFeatureValues(document, media, &active, scopes.as_slice());
            if registry_changed || font_features_changed {
                // These active-style owners may update outside recalc. Preserve
                // their pending invalidation even after their registries are current.
                document_owner.InvalidateAllStyles();
                self.matched_properties_cache.Clear();
            }
        }
        let document = &*document_owner;
        let root_style = document
            .Node(document.Root())
            .Children()
            .iter()
            .copied()
            .find(|&index| document.Node(index).Type() == DOMNodeType::kElement)
            .and_then(|index| document.ResolvedStyleFor(index))
            .map(|style| style.computed_style_owner.clone());
        let root_font_size = root_style.as_ref().map_or_else(
            || {
                unsafe { &*source_style.Get() }
                    .GetFontDescription()
                    .ComputedSize()
            },
            |style| unsafe { &*style.Get() }.GetFontDescription().ComputedSize(),
        );
        let environment = CascadeEnvironment::new(environment_variables);
        let attributes_source = PersistentAttributeSource::new(document, element, true);
        let attributes_state = CascadeAttributeState::new();
        let attributes = AttributeResolver::new(&attributes_source, &attributes_state, false);
        let images = DocumentURLImageResolver {
            document,
            originating_index: element,
        };
        let containers =
            crate::resolver::production_container_runtime::ProductionContainerRuntime {
                document,
                media,
                states: &self.container_states,
                snapped_dependencies: Some(&self.snapped_query_dependencies),
                stored_custom: &self.custom_properties,
                current_styles: None,
                current_custom: None,
                environment: environment_variables,
                registered: Some(
                    self.registered_container_properties
                        .as_deref()
                        .unwrap_or(&self.property_registry),
                ),
            };
        let selector_backend = {
            let mut selectors = self.selectors.borrow_mut();
            selectors.page_is_active = page_active;
            selectors.StyleMatchSession(document).Backend()
        };
        let mut collaborators = ProductionBaseStyleCollaborators::ordinary(root_font_size);
        collaborators.html_quirks_user_agent_rules = rules.html_quirks_user_agent;
        collaborators.forced_colors_user_agent_rules = rules.forced_colors_user_agent;
        collaborators.pseudo_element_user_agent_rules = rules.marker_user_agent;
        collaborators.fullscreen_user_agent_rules = rules.fullscreen_user_agent;
        collaborators.root_style = root_style;
        collaborators.color_scheme_settings = self.color_scheme_settings;
        collaborators.text_link_text_color = self.resolver_dependencies.text_link_text_color;
        collaborators.link_color = self.resolver_dependencies.link_color;
        collaborators.visited_link_color = self.resolver_dependencies.visited_link_color;
        collaborators.active_link_color = self.resolver_dependencies.active_link_color;
        collaborators.pseudo_id = pseudo_id;
        collaborators.scrollbar = scrollbar.map(Rc::new);
        collaborators.scrollbar_part = part;
        collaborators.subject_node = Some(element);
        collaborators.parent_custom_properties =
            self.custom_properties.get(&element).map(Rc::as_ref);
        collaborators.container_runtime = Some(&containers);
        collaborators.substitution_context = SubstitutionContext {
            environment: Some(&environment),
            attributes: Some(&attributes),
        };
        collaborators.image_resolver = Some(&images);
        collaborators.property_registry = Some(&self.property_registry);
        collaborators.function_registry = Some(&functions);
        collaborators.font_metrics = self.font_metrics.as_deref();
        collaborators.matched_properties_cache = Some(self.matched_properties_cache.clone());
        collaborators.rule_collections = Some(Rc::new(ProductionRuleCollectionCache::default()));
        collaborators.resolver_batch = Some(Rc::new(ProductionResolverBatch::ForMediaControls(
            rules.media_controls_user_agent.clone(),
            rules.forced_media_controls_user_agent.clone(),
        )));
        collaborators.declarations = Some(self.declarations.clone());
        collaborators.vtt_style_sheets = Some(self.vtt_style_sheets.clone());
        collaborators.selectors = Some(self.selectors.clone());
        collaborators.selector_backend = Some(selector_backend);
        collaborators.interaction = self.selectors.borrow().interaction;
        let output = ApplyBaseStyleBuilderForElement(ProductionBaseStyleInputs {
            matching: ProductionRuleMatchingInputs {
                document,
                element_index: element,
                media,
                html_user_agent_rules: rules.html_user_agent,
                svg_user_agent_rules: rules.svg_user_agent,
                mathml_user_agent_rules: rules.mathml_user_agent,
                author_rule_sets: rules.author,
            },
            parent: Some(source_style),
            collaborators,
        })
        .map_err(|_| DocumentStyleError::Unsupported("production-scrollbar-style-resolution"))?;
        self.resolver_dependencies.Merge(&output.metrics);
        let mut builder = output.style;
        environment.ApplyState(&mut builder);
        attributes_state.ApplyState(&mut builder);
        self.ResolveFontFeatureValues(&mut builder);
        let style = Persistent::from_ptr(builder.TakeStyle() as *mut ComputedStyle);
        if scrollbar.is_some()
            && unsafe { &*style.Get() }.DependsOnFontMetrics()
            && document_owner.Node(source_node).Type() == DOMNodeType::kElement
        {
            document_owner.SetScrollbarPseudoElementStylesDependOnFontMetrics(source_node, true);
        }
        Ok(Some(style))
    }

    // CSSFontSelector resolves a copy of the description independently for each
    // requested CSS family before selecting a face. The immutable family map
    // expresses that semantic boundary without exposing Style's registry or
    // live callbacks to FontEngine. The symbolic alternates remain canonical.
    pub(super) fn ResolveFontFeatureValues(&self, builder: &mut ComputedStyleBuilder) {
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
            let storage = self
                .font_feature_values
                .FontFeatureValuesForFamily(current.FamilyName());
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
        production_style_builder::StageFontDescription(builder, &description);
    }

    pub(super) fn CollectRules(
        &mut self,
        document: &Document,
        index: usize,
        media: &MediaValuesCachedData,
        sheets: &[(&CSSStyleSheet, CascadeOrigin)],
        scoped_sheets: &HashMap<usize, Vec<(&CSSStyleSheet, CascadeOrigin)>>,
        pseudo: Option<PseudoStyleKind>,
        computed_style: Option<&HashMap<usize, Persistent<ComputedStyle>>>,
        custom: Option<&HashMap<usize, Rc<CustomProperties>>>,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
        serialization_scope: Option<crate::serialization_style_query::SerializationRuleScope>,
    ) -> Result<CollectedRules, DocumentStyleError> {
        let for_serialization = serialization_scope.is_some();
        let mut trace = browser_tracing::span("style_match", "StyleEngine.CollectRules");
        trace.set("node_id", document.Node(index).Id() as f64);
        trace.set("pseudo", pseudo.map_or(0, |kind| kind.Id().value()) as f64);
        trace.set("sheets", sheets.len() as f64);
        let node = document.Node(index);
        let values = DocumentMediaValues::new(document, media);
        let evaluator = crate::media_queries::media_query_backend::ForMediaValues(&values);
        let owner_media_rejected = sheets
            .iter()
            .enumerate()
            .filter_map(|(sheet_index, &(sheet, _))| {
                (!sheet.owner_media_conditions.iter().all(|condition| {
                    let query = self
                        .media_query_cache
                        .entry(condition.clone())
                        .or_insert_with(|| Rc::new(ParseMediaQuerySet(condition)))
                        .clone();
                    evaluator.Eval(query.as_ref())
                }))
                .then_some(sheet_index)
            })
            .collect::<HashSet<_>>();
        let mut cascade_result = MatchResult::default();
        let mut direct_rules = Vec::new();
        let mut serialization_declarations = Vec::new();
        {
            let registered_container_properties = self
                .registered_container_properties
                .as_deref()
                .unwrap_or(&self.property_registry);
            let container_runtime =
                crate::resolver::production_container_runtime::ProductionContainerRuntime {
                    document,
                    media,
                    states: &self.container_states,
                    snapped_dependencies: Some(&self.snapped_query_dependencies),
                    stored_custom: &self.custom_properties,
                    current_styles: computed_style,
                    current_custom: custom,
                    environment: environment_variables,
                    registered: Some(registered_container_properties),
                };
            self.translated_rule_shadow_stats.elements_probed += 1;
            let pseudo_request = match pseudo {
                None => crate::production_rule_context::ProductionPseudoRequest::Element(),
                Some(PseudoStyleKind::BeforeMarker) => {
                    crate::production_rule_context::ProductionPseudoRequest::NestedPseudo(
                        PseudoId::kPseudoIdBefore,
                        PseudoId::kPseudoIdMarker,
                    )
                }
                Some(PseudoStyleKind::AfterMarker) => {
                    crate::production_rule_context::ProductionPseudoRequest::NestedPseudo(
                        PseudoId::kPseudoIdAfter,
                        PseudoId::kPseudoIdMarker,
                    )
                }
                Some(pseudo) => crate::production_rule_context::ProductionPseudoRequest::Pseudo(
                    pseudo.Id(),
                    None,
                ),
            };
            let defer_author_until_after_slotted = pseudo.is_some_and(|kind| {
                kind.Id()
                    == layout_style::style::computed_style_constants::PseudoId::kPseudoIdPlaceholder
            });
            let mut direct = Vec::<(
                usize,
                CascadeOrigin,
                Rc<crate::rule_set::RuleSet<crate::production_style_sheet::Backend>>,
                Option<usize>,
            )>::new();
            for (sheet_index, &(sheet, origin)) in sheets.iter().enumerate() {
                if serialization_scope.is_some_and(|scope| !scope.Includes(origin)) {
                    continue;
                }
                let expected_mode = if for_serialization && origin == CascadeOrigin::kUser {
                    self.typed_sheets
                        .get(&(sheet.Identity(), sheet.Revision()))
                        .map(|typed| typed.contents.ParserContext().Mode())
                } else {
                    ExpectedSheetParserMode(document, origin)
                };
                let Some(expected_mode) = expected_mode else {
                    continue;
                };
                let key = (sheet.Identity(), sheet.Revision());
                let (Some(typed), Some(rule_set)) = (
                    self.typed_sheets.get(&key),
                    self.translated_rule_sets.get(&key).cloned(),
                ) else {
                    continue;
                };
                if typed.contents.ParserContext().Mode() != expected_mode {
                    continue;
                }
                if owner_media_rejected.contains(&sheet_index) {
                    self.translated_rule_shadow_stats.skipped_owner_media += 1;
                    continue;
                }
                if origin == CascadeOrigin::kUserAgent
                    && !UserAgentSheetAppliesToDocument(sheet, document, media, node.Namespace())
                {
                    continue;
                }
                let scope_root = document.TreeScopeRoot(index);
                let implicit_scope_trigger =
                    if document.IsStyleSheetAdoptedByTreeScope(sheet.Identity(), scope_root) {
                        document.AdoptedStyleSheetImplicitScopeTrigger(sheet.Identity(), scope_root)
                    } else {
                        document
                            .FindNodeById(sheet.owner_node_id)
                            .and_then(|owner| document.ParentOrShadowHostElement(owner))
                    };
                direct.push((sheet_index, origin, rule_set, implicit_scope_trigger));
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
                let inputs = direct
                    .iter()
                    .filter(|(_, candidate_origin, _, _)| *candidate_origin == origin)
                    .map(|(sheet_index, _, rule_set, implicit_scope_trigger)| {
                        crate::production_rule_matching::ProductionRuleSetInput {
                            sheet_index: *sheet_index,
                            rule_set: rule_set.clone(),
                            implicit_scope_trigger: *implicit_scope_trigger,
                        }
                    })
                    .collect::<Vec<_>>();
                let collection =
                    crate::production_rule_matching::CollectProductionRuleMatchesIntoWithPurpose(
                        &inputs,
                        document,
                        index,
                        &mut self.selectors.borrow_mut(),
                        origin,
                        &pseudo_request,
                        Some(&container_runtime),
                        &mut cascade_result,
                        for_serialization,
                    );
                ConsumeProductionRuleCollection(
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
                    crate::production_rule_matching::ProductionPartRuleScopes(document, index)
                });
                let current_part_names = part_rule_scopes
                    .as_ref()
                    .and_then(|scopes| scopes.first())
                    .map(|(_, names)| names.clone());

                let mut collect_scope = |
                    scope_root: usize,
                    pass: crate::production_rule_matching::ProductionShadowRulePass,
                | {
                    let scope_sheets = scoped_sheets
                        .get(&scope_root)
                        .map_or(&[][..], Vec::as_slice);
                    let mut owners = Vec::<(
                        usize,
                        Rc<crate::rule_set::RuleSet<crate::production_style_sheet::Backend>>,
                        Option<usize>,
                    )>::new();
                    for (sheet_index, &(sheet, origin)) in scope_sheets.iter().enumerate() {
                        if origin != CascadeOrigin::kAuthor
                            || !sheet.owner_media_conditions.iter().all(|condition| {
                                let query = self
                                    .media_query_cache
                                    .entry(condition.clone())
                                    .or_insert_with(|| Rc::new(ParseMediaQuerySet(condition)))
                                    .clone();
                                evaluator.Eval(query.as_ref())
                            })
                        {
                            continue;
                        }
                        let key = (sheet.Identity(), sheet.Revision());
                        let (Some(typed), Some(rule_set)) = (
                            self.typed_sheets.get(&key),
                            self.translated_rule_sets.get(&key).cloned(),
                        ) else {
                            continue;
                        };
                        if typed.contents.ParserContext().Mode() != DocumentParserMode(document) {
                            continue;
                        }
                        let implicit_scope_trigger = if document
                            .IsStyleSheetAdoptedByTreeScope(sheet.Identity(), scope_root)
                        {
                            document.AdoptedStyleSheetImplicitScopeTrigger(
                                sheet.Identity(),
                                scope_root,
                            )
                        } else {
                            document
                                .FindNodeById(sheet.owner_node_id)
                                .and_then(|owner| document.ParentOrShadowHostElement(owner))
                        };
                        owners.push((
                            sheet_index,
                            rule_set,
                            implicit_scope_trigger,
                        ));
                    }
                    let inputs = owners
                        .iter()
                        .map(
                            |(sheet_index, rule_set, implicit_scope_trigger)| {
                                crate::production_rule_matching::ProductionRuleSetInput {
                                    sheet_index: *sheet_index,
                                    rule_set: rule_set.clone(),
                                    implicit_scope_trigger: *implicit_scope_trigger,
                                }
                            },
                        )
                        .collect::<Vec<_>>();
                    let collection =
                        crate::production_rule_matching::CollectProductionShadowRuleMatchesIntoWithPurpose(
                            &inputs,
                            document,
                            shadow_matching_index,
                            &mut self.selectors.borrow_mut(),
                            scope_root,
                            &pass,
                            Some(&container_runtime),
                            &mut cascade_result,
                    for_serialization,
                        );
                    ConsumeProductionRuleCollection(
                        &mut self.translated_rule_shadow_stats,
                        scope_sheets,
                        inputs.len(),
                        Some(if matches!(pass, crate::production_rule_matching::ProductionShadowRulePass::ElementScope(_)) {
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
                            crate::production_rule_matching::ProductionShadowRulePass::Host,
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
                        crate::production_rule_matching::ProductionShadowRulePass::Slotted,
                    );
                }

                if pseudo.is_none() {
                    let element_scope = document
                        .TreeScopeRoot(document.CorrespondingSVGElement(index).unwrap_or(index));
                    collect_scope(
                        element_scope,
                        crate::production_rule_matching::ProductionShadowRulePass::ElementScope(
                            document
                                .IsInShadowTree(index)
                                .then(|| current_part_names.clone())
                                .flatten(),
                        ),
                    );

                    for (scope_root, names) in part_rule_scopes.into_iter().flatten() {
                        collect_scope(
                            scope_root,
                            crate::production_rule_matching::ProductionShadowRulePass::Part(names),
                        );
                    }
                }

                if defer_author_until_after_slotted {
                    let inputs = direct
                        .iter()
                        .filter(|(_, origin, _, _)| *origin == CascadeOrigin::kAuthor)
                        .map(|(sheet_index, _, rule_set, implicit_scope_trigger)| {
                            crate::production_rule_matching::ProductionRuleSetInput {
                                sheet_index: *sheet_index,
                                rule_set: rule_set.clone(),
                                implicit_scope_trigger: *implicit_scope_trigger,
                            }
                        })
                        .collect::<Vec<_>>();
                    let collection =
                        crate::production_rule_matching::CollectProductionRuleMatchesIntoWithPurpose(
                            &inputs,
                            document,
                            index,
                            &mut self.selectors.borrow_mut(),
                            CascadeOrigin::kAuthor,
                            &pseudo_request,
                            Some(&container_runtime),
                            &mut cascade_result,
                    for_serialization,
                        );
                    ConsumeProductionRuleCollection(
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

    // Element::UpdatePseudoElement(kOverscrollAreaParent), source element.cc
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
        rule_sets: &ProductionResolverRuleSets,
        rule_collections: &Rc<
            crate::resolver::production_style_resolver::ProductionRuleCollectionCache,
        >,
        resolver_batch: &Rc<crate::resolver::production_style_resolver::ProductionResolverBatch>,
        current_styles: &HashMap<usize, Persistent<ComputedStyle>>,
        current_custom: &HashMap<usize, Rc<CustomProperties>>,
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
        let attribute_state = CascadeAttributeState::new();
        let attributes = AttributeResolver::new(&attribute_source, &attribute_state, false);
        let environment_state = CascadeEnvironment::new(environment);
        let mut collaborators =
            crate::resolver::production_style_resolver::ProductionBaseStyleCollaborators::ordinary(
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
                .StyleMatchSession(document)
                .Backend(),
        );
        collaborators.interaction = self.selectors.borrow().interaction;
        collaborators.color_scheme_settings = self.color_scheme_settings;
        let output = crate::resolver::production_style_resolver::ApplyBaseStyleBuilderForElement(
            crate::resolver::production_style_resolver::ProductionBaseStyleInputs {
                matching:
                    crate::resolver::production_style_resolver::ProductionRuleMatchingInputs {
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
        self.resolver_dependencies.Merge(&output.metrics);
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
        function_registry: Option<&crate::production_style_sheet::ProductionFunctionRegistry>,
        has_layout_context: bool,
        has_nested_marker: bool,
        production_rule_sets: Option<&ProductionResolverRuleSets>,
        rule_collections: &Rc<
            crate::resolver::production_style_resolver::ProductionRuleCollectionCache,
        >,
        resolver_batch: &Rc<crate::resolver::production_style_resolver::ProductionResolverBatch>,
        current_styles: &HashMap<usize, Persistent<ComputedStyle>>,
        current_custom: &HashMap<usize, Rc<CustomProperties>>,
        root_style: Option<&ComputedStyle>,
    ) -> Result<Option<ResolvedPseudoOutput>, DocumentStyleError> {
        let mut trace = browser_tracing::span("style_resolve", "StyleEngine.ResolvePseudoStyle");
        trace.set("node_id", document.Node(index).Id() as f64);
        trace.set("pseudo", kind.Id().value() as f64);
        trace.set("rules", rules.rules.len() as f64);
        let node = document.Node(index);
        let parent = unsafe { &*originating.computed_style_owner.Get() };
        if !has_layout_context
            || (kind != PseudoStyleKind::Placeholder && !parent.CanGeneratePseudoElement(kind.Id()))
        {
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
        if rules.rules.is_empty() {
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
        let resolver_environment = CascadeEnvironment::new(environment_variables);
        let resolver_attribute_source = PersistentAttributeSource::new(document, index, true);
        let resolver_attribute_state = CascadeAttributeState::new();
        let resolver_attributes =
            AttributeResolver::new(&resolver_attribute_source, &resolver_attribute_state, false);
        let resolver_substitution = SubstitutionContext {
            environment: Some(&resolver_environment),
            attributes: Some(&resolver_attributes),
        };
        let resolver_images = DocumentURLImageResolver {
            document,
            originating_index: index,
        };
        let parent_handle = originating.computed_style_owner.clone();
        let root_handle = root_style
            .map(|style| Persistent::from_ptr(style as *const ComputedStyle as *mut ComputedStyle));
        let registered_container_properties = self
            .registered_container_properties
            .as_deref()
            .unwrap_or(&self.property_registry);
        let container_runtime =
            crate::resolver::production_container_runtime::ProductionContainerRuntime {
                document,
                media,
                states: &self.container_states,
                snapped_dependencies: Some(&self.snapped_query_dependencies),
                stored_custom: &self.custom_properties,
                current_styles: Some(current_styles),
                current_custom: Some(current_custom),
                environment: environment_variables,
                registered: Some(registered_container_properties),
            };
        let selector_backend = self
            .selectors
            .borrow_mut()
            .StyleMatchSession(document)
            .Backend();
        let mut collaborators =
            crate::resolver::production_style_resolver::ProductionBaseStyleCollaborators::ordinary(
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
        collaborators.text_link_text_color = self.resolver_dependencies.text_link_text_color;
        collaborators.link_color = self.resolver_dependencies.link_color;
        collaborators.visited_link_color = self.resolver_dependencies.visited_link_color;
        collaborators.active_link_color = self.resolver_dependencies.active_link_color;
        collaborators.pseudo_id = kind.Id();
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
        let animation_samples =
            animation_subject.map(|subject| document.AnimationStyles(document.Node(subject).Id()));
        let animation_interpolations = match animation_samples {
            Some(samples) if !samples.is_empty() => Some(
                crate::resolver::production_style_cascade::ParseAnimationInterpolations(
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
                crate::resolver::production_style_cascade::ParseTransitionInterpolations(
                    samples,
                    DocumentParserMode(document),
                )
                .map_err(|_| DocumentStyleError::Unsupported("pseudo-transition-sample-parse"))?,
            ),
            _ => None,
        };
        collaborators.animations = animation_interpolations.as_ref();
        collaborators.transitions = transition_interpolations.as_ref();
        collaborators.matched_properties_cache = Some(self.matched_properties_cache.clone());
        collaborators.selectors = Some(self.selectors.clone());
        collaborators.selector_backend = Some(selector_backend);
        collaborators.interaction = self.selectors.borrow().interaction;
        match crate::resolver::production_style_resolver::ApplyBaseStyleBuilderForElement(
            crate::resolver::production_style_resolver::ProductionBaseStyleInputs {
                matching:
                    crate::resolver::production_style_resolver::ProductionRuleMatchingInputs {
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
        ) {
            Ok(output) => {
                let metrics = &output.metrics;
                self.resolver_dependencies.Merge(metrics);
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
                    && parent.ListStylePosition() == foundation::EListStylePosition::kOutside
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
                if !has_nested_marker && !kind.IsNestedMarker() {
                    if let Some(old) = document.ResolvedStyleFor(index) {
                        let cached = unsafe { &*old.computed_style_owner.Get() }
                            .GetCachedPseudoElementStyleWithoutArgument(kind.Id());
                        if unsafe { cached.as_ref() }.is_some_and(|old| {
                            old == computed_style
                                && old.HasAttrFunction() == computed_style.HasAttrFunction()
                        }) {
                            style = Persistent::from_ptr(cached as *mut ComputedStyle);
                        }
                    }
                }
                let computed_style = unsafe { &*style.Get() };
                parent.AddCachedPseudoElementStyle(
                    style.Get(),
                    kind.Id(),
                    &foundation::g_null_atom,
                );
                if computed_style.Display() == EDisplay::kNone
                    || (matches!(kind, PseudoStyleKind::Before | PseudoStyleKind::After)
                        && computed_style.ContentPreventsBoxGeneration())
                    || (matches!(
                        kind,
                        PseudoStyleKind::Marker
                            | PseudoStyleKind::BeforeMarker
                            | PseudoStyleKind::AfterMarker
                    ) && computed_style.ContentPreventsBoxGeneration())
                {
                    return Ok(None);
                }
                return Ok(Some(ResolvedPseudoOutput {
                    pseudo: Self::ProjectPseudoElement(style)?,
                    custom_properties: output.custom_properties,
                }));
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
                return Err(DocumentStyleError::Unsupported(
                    "production-pseudo-style-resolver",
                ));
            }
        }
        unreachable!("pseudo resolver returns from both result branches")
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
        function_registry: Option<&crate::production_style_sheet::ProductionFunctionRegistry>,
        has_layout_context: bool,
        production_rule_sets: &ProductionResolverRuleSets,
        rule_collections: &Rc<
            crate::resolver::production_style_resolver::ProductionRuleCollectionCache,
        >,
        resolver_batch: &Rc<crate::resolver::production_style_resolver::ProductionResolverBatch>,
        current_styles: &HashMap<usize, Persistent<ComputedStyle>>,
        current_custom: &HashMap<usize, Rc<CustomProperties>>,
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
                let image = unsafe { &*(data as *const ImageContentData) }.GetImage();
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
                    });
                } else if let Some(shader) = unsafe { image.as_ref() }.and_then(|image| {
                    layout_style_paint::paint_style_export::ExportGeneratedImageShader(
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
