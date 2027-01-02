// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Resolve SVG resource lengths and publish their styles after the element walk.
use super::*;

// svg_length_context.cc:55-94. The package boundary schedules the source
// substitution/parse at Style's existing SVG resource publication point; the
// authored SVGLength retains the resulting compiled value owner.
fn ResolveSVGMarkerLengthValues(
    document: &StyleDocument,
    node: usize,
    context: &ContainerQueryEvaluator<'_>,
) -> Result<Arc<layout_style::css::svg_length_value::SVGMarkerLengthValues>, DocumentStyleError> {
    let inputs = document.Query(node).node.SVGMarkerLengthInputs();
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
fn ResolveSVGRegionLengthValues(
    document: &StyleDocument,
    node: usize,
    context: &ContainerQueryEvaluator<'_>,
) -> Result<
    Option<Arc<layout_style::css::svg_length_value::SVGRegionLengthValues>>,
    DocumentStyleError,
> {
    let Some(inputs) = document.Query(node).node.SVGRegionLengthInputs() else {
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
    document: &StyleDocument,
    node: usize,
    context: &ContainerQueryEvaluator<'_>,
    inputs: &[&style_parser::svg_length_parser::SVGLengthInput],
) -> Result<Vec<Arc<crate::css_numeric_literal_value::CSSNumericLiteralValue>>, DocumentStyleError>
{
    use style_parser::svg_length_parser::SVGLengthInput;
    let empty = CustomProperties::default();
    let custom = context.custom(node).unwrap_or(&empty);
    let mode = match document.Query(document.Root()).DocumentInfo().mode {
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
        document.Query(node).node.Namespace() == DOMNamespace::kHTML,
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
fn ResolveSVGMarkerLengths(
    document: &StyleDocument,
    resident_svg_styles: &HashSet<usize>,
    changed_style_nodes: &HashSet<usize>,
    containers: &ContainerQueryEvaluator<'_>,
    stats: &mut StyleUpdateStats,
    impact: &mut StyleUpdateImpact,
) -> Result<Vec<(usize, ResolvedStyleResources)>, DocumentStyleError> {
    let mut trace = browser_tracing::span("style_resolve", "StyleEngine.ResolveSVGMarkerLengths");
    let mut updates = Vec::new();
    let mut markers = 0;
    for node in resident_svg_styles.iter().copied() {
        // SVGMarkerElement's lengths, and the x/y/width/height of a <filter>
        // element or filter primitive.
        let is_marker = document.Query(node).node.IsElement("marker", DOMNamespace::kSVG);
        if !is_marker && document.Query(node).node.SVGRegionLengthInputs().is_none() {
            continue;
        }
        let Some(current) = document.Query(node).style else {
            continue;
        };
        markers += 1;
        let computed_style = unsafe { current.computed_style_owner.Get().as_ref() };
        let (resolved_marker_lengths, resolved_region_lengths) = if is_marker {
            (
                Some(ResolveSVGMarkerLengthValues(document, node, containers)?),
                None,
            )
        } else {
            (
                None,
                ResolveSVGRegionLengthValues(document, node, containers)?,
            )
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
        let current_resources = document.Query(node).Resources();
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
    trace.set("arena_nodes", document.Query(document.Root()).DocumentInfo().node_count as f64);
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
        (depth, document.Query(*node).node.Id())
    });
    Ok(updates)
}

impl DocumentStyleEngine {
    pub(super) fn PublishSVGResourceStyles(
        &mut self,
        document_owner: &mut StyleDocument,
        media: &MediaValuesCachedData,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
        changed_style_nodes: &HashSet<usize>,
        pending_custom_properties: &NodeCustomPropertiesMap,
        stats: &mut StyleUpdateStats,
        impact: &mut StyleUpdateImpact,
    ) -> Result<(), DocumentStyleError> {
        let document = &*document_owner;
        self.svg_style_elements.retain(|index| {
            document.Query(*index).style.is_some()
                && document.Query(*index).node.Namespace() == DOMNamespace::kSVG
        });
        for &index in changed_style_nodes {
            if document.Query(index).node.Namespace() == DOMNamespace::kSVG {
                self.svg_style_elements.insert(index);
            } else {
                self.svg_style_elements.remove(&index);
            }
        }
        let svg_updates = ResolveSVGMarkerLengths(
            document,
            &self.svg_style_elements,
            changed_style_nodes,
            &ContainerQueryEvaluator {
                engine: self.container_query.as_ref(),
                document,
                media,
                states: &self.container_states,
                snapped_dependencies: None,
                stored_custom: &self.custom_properties,
                current_styles: None,
                current_custom: Some(pending_custom_properties),
                environment: environment_variables,
                registered: Some(&self.property_registry),
            },
            stats,
            impact,
        )?;
        let _publish_trace =
            browser_tracing::span("style_commit", "StyleEngine.PublishSVGResourceStyles");
        for (index, resources) in svg_updates {
            document_owner.SetComputedStyle(index, ComputedStyleChange::Resources(resources), false);
        }
        Ok(())
    }
}
