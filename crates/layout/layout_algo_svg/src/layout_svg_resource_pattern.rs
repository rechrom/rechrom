//! LayoutSVGResourcePattern. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/layout/svg/layout_svg_resource_pattern.{h,cc}, with the attribute
//! collection of core/svg/svg_pattern_element.cc (CollectPatternAttributes,
//! the href chain).
//!
//! The pattern collects its attributes once (attributes_,
//! should_collect_pattern_attributes_), records its content into the
//! backend-neutral pattern record (AsPaintRecord, the cc PaintRecord the
//! PaintShader tiles) and shares the shader by `Arc` with every client
//! through pattern_map_. Ported from the pattern section of
//! style/svg_paint_server.rs, which Phase LD R2 deletes.
#![allow(non_snake_case)]
use crate::layout_svg_resource_container::{kPaintInvalidation, SVGResourceClientKey};
use crate::layout_svg_resource_paint_server::{
    ApplyPreserveAspectRatio, Attribute, IsInCanvasSubtree, IsSVGElementNamed,
    LayoutSVGResourcePaintServer, LengthAxis, LocalFragment, MapPoint, Multiply, ParseLength,
    ParseTransformList, ParseViewBox, QuantizedPaintServerOpacity, Reference, RenderStyle, ResolveContentPaintServer, ResolveFragment, ResolveFragmentInScope,
    ResourceInputStamp, Translation, ViewportFor,
};
use foundation::{Traceable, Visitor};
use layout_base::internal::layout_input::LiveNode;
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::paint_input::PaintShader;
use layout_style::style::computed_style::ComputedStyle;
use layout_style_paint::style_paint_values as values;
use paint_input_types::layout_input::{Offset, SvgShapeData, SvgViewBoxData, TransformMatrix};
use paint_input_types::paint_input::{
    PaintBlendMode, PaintFilterOperation, PaintFilterType, PaintMaskMode, PaintShaderKind,
    SvgClipLength, SvgClipPathGraph, SvgClipText, SvgClipTextAnchor, SvgClipTextPath,
    SvgMarkerPrimitive, SvgMaskGraph, SvgMaskUnits, SvgPatternCommand, SvgPatternData,
    SvgPatternImage, SvgPatternReferenceFilter, SvgPatternText,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

/// attributes_ (pattern.h:84-87) as the shader built from them at paint
/// opacity 1, with the inputs the collection and the content recording
/// read. None `base`: the pattern paints nothing.
struct CollectedPatternData {
    stamp: ResourceInputStamp,
    base: Option<Arc<PaintShader>>,
}

/// One pattern_map_ entry (PatternData, pattern.h:89-91): the shader
/// `client` paints with at its paint opacity.
struct PatternMapEntry {
    opacity: u32,
    shader: Arc<PaintShader>,
}

#[repr(C)]
pub struct LayoutSVGResourcePattern {
    server: LayoutSVGResourcePaintServer,
    // attributes_ + should_collect_pattern_attributes_ (pattern.h:84-88):
    // None means the attributes must be collected again.
    attributes: RefCell<Option<CollectedPatternData>>,
    // pattern_map_ (pattern.h:89-91): the per-client pattern, shared by
    // `Arc`. Filled after SVGResources::GetPaintServer ran FindCycle.
    pattern_map: RefCell<HashMap<SVGResourceClientKey, PatternMapEntry>>,
}
impl LayoutSVGResourcePattern {
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        Self {
            server: LayoutSVGResourcePaintServer::new(element, LayoutObjectClass::SvgResourcePattern),
            attributes: RefCell::new(None),
            pattern_map: RefCell::new(HashMap::new()),
        }
    }
    pub fn GetName(&self) -> &'static str {
        "LayoutSVGResourcePattern"
    }

    /// layout_svg_resource_pattern.cc:62-68.
    pub fn RemoveAllClientsFromCache(&self) {
        self.pattern_map.borrow_mut().clear();
        // should_collect_pattern_attributes_ = true.
        *self.attributes.borrow_mut() = None;
        // To<SVGPatternElement>(*GetElement()).InvalidateDependentPatterns().
        self.InvalidateDependentServers();
        self.MarkAllClientsForInvalidation(kPaintInvalidation);
    }

    /// layout_svg_resource_pattern.cc:91-100.
    pub fn RemoveClientFromCache(&self, client: SVGResourceClientKey) -> bool {
        self.pattern_map.borrow_mut().remove(&client).is_some()
    }

    /// ApplyShader (layout_svg_resource_pattern.cc:185-222): the pattern
    /// for `client`, from pattern_map_ or built once (PatternForClient,
    /// cc:102-115). The tile maps objectBoundingBox units over the reference
    /// box at paint (PaintShader::unit_coordinates), so the entry depends on
    /// the client only through its paint opacity.
    pub fn ShaderFor(
        &self,
        client: &LayoutObject,
        _reference_box: foundation::gfx::RectF,
        opacity: f32,
    ) -> Option<Arc<PaintShader>> {
        let key = SVGResourceClientKey::ForElement(client)?;
        self.EnsureAttributes();
        let opacity = QuantizedPaintServerOpacity(opacity);
        if let Some(entry) = self.pattern_map.borrow().get(&key) {
            if entry.opacity == opacity.to_bits() {
                return Some(Arc::clone(&entry.shader));
            }
        }
        let base = self
            .attributes
            .borrow()
            .as_ref()
            .and_then(|collected| collected.base.clone())?;
        let shader = if opacity == 1.0 {
            base
        } else {
            let mut shader = (*base).clone();
            if let Some(pattern) = base.pattern.as_ref() {
                shader.pattern = Some(Arc::new(SvgPatternData {
                    opacity,
                    ..pattern.as_ref().clone()
                }));
            }
            Arc::new(shader)
        };
        self.pattern_map.borrow_mut().insert(
            key,
            PatternMapEntry {
                opacity: opacity.to_bits(),
                shader: Arc::clone(&shader),
            },
        );
        Some(shader)
    }

    /// LayoutSVGContainer::IsChildAllowed (pattern content is ordinary SVG).
    pub fn IsChildAllowed(&self, child: *mut LayoutObject, _style: &ComputedStyle) -> bool {
        unsafe { child.as_ref() }.is_some_and(|child| {
            child.IsSVG() && !child.IsSVGInline() && !child.IsSVGInlineText() && !child.IsSVGRoot()
        })
    }

    /// The `should_collect_pattern_attributes_` check of PatternForClient
    /// (cc:70-89): collect and record again when invalidated, or when an
    /// input the last collection read changed (see `ResourceInputStamp`).
    /// Returns the collection generation.
    pub(crate) fn EnsureAttributes(&self) -> u64 {
        let Some(node) = self.GetNode() else {
            return self.AttributesGeneration();
        };
        let current = self
            .attributes
            .borrow()
            .as_ref()
            .is_some_and(|collected| collected.stamp.IsCurrent(node));
        if !current {
            let mut trace = browser_tracing::span("layout", "LayoutSVGResourcePattern.Collect");
            let mut stamp = ResourceInputStamp::default();
            let mut resolving = HashSet::from([node.Index()]);
            let base = self
                .BuildPatternData(node, 1.0, &mut resolving, &mut stamp)
                .map(Arc::new);
            trace.set("built", base.is_some() as u8 as f64);
            *self.attributes.borrow_mut() = Some(CollectedPatternData { stamp, base });
            self.pattern_map.borrow_mut().clear();
            self.BumpAttributesGeneration();
        }
        self.AttributesGeneration()
    }

    /// This pattern recorded into another resource's content at `opacity`
    /// (a content shape painting `fill: url(#pattern)`). The caller holds
    /// this pattern in `resolving`; the inputs go to the outer `stamp`.
    pub(crate) fn BuildPatternShader(
        &self,
        opacity: f32,
        resolving: &mut HashSet<usize>,
        stamp: &mut ResourceInputStamp,
    ) -> Option<PaintShader> {
        let node = self.GetNode()?;
        self.BuildPatternData(node, opacity, resolving, stamp)
    }

    /// SVGPatternElement::CollectPatternAttributes over the href chain
    /// (svg_pattern_element.cc:194-260): the first element that specifies
    /// an attribute supplies it, the first with children supplies the
    /// content. A circular href ends collection without a pattern. Each
    /// element read after this one registers this pattern as an incoming
    /// href reference.
    fn CollectPatternAttributes<'a>(
        &self,
        start: LiveNode<'a>,
        stamp: &mut ResourceInputStamp,
    ) -> Option<PatternAttributes<'a>> {
        let mut output = PatternAttributes::default();
        let mut visited = HashSet::new();
        let mut current = Some(start);
        while let Some(node) = current {
            if !visited.insert(node.Index()) {
                return None;
            }
            if !IsSVGElementNamed(node, "pattern") {
                return None;
            }
            stamp.Element(node);
            if node != start {
                if let Some(object) = unsafe {
                    layout_base::internal::layout_object::LayoutObjectFromNode(node).as_ref()
                }
                .filter(|object| object.RuntimeClass().IsSVGPaintServer())
                {
                    crate::layout_svg_resource_container::Downcast::<LayoutSVGResourcePaintServer>(
                        object,
                    )
                    .AddHrefDependent(start.Handle());
                }
            }
            if output.object_bounding_box.is_none() {
                output.object_bounding_box = node
                    .FastGetAttribute("patternUnits")
                    .map(|value| value != "userSpaceOnUse");
            }
            if output.content_object_bounding_box.is_none() {
                output.content_object_bounding_box = node
                    .FastGetAttribute("patternContentUnits")
                    .map(|value| value == "objectBoundingBox");
            }
            if output.transform.is_none() {
                if let Some(value) = node.FastGetAttribute("patternTransform") {
                    output.transform = Some(ParseTransformList(value)?);
                }
            }
            let read = |slot: &mut Option<String>, name: &str| {
                if slot.is_none() {
                    *slot = Attribute(node, name);
                }
            };
            read(&mut output.x, "x");
            read(&mut output.y, "y");
            read(&mut output.width, "width");
            read(&mut output.height, "height");
            read(&mut output.preserve_aspect_ratio, "preserveAspectRatio");
            if output.view_box.is_none() {
                if let Some(value) = node.FastGetAttribute("viewBox") {
                    // Preserve a malformed specified viewBox as an invalid
                    // pattern, rather than inheriting a referenced element's.
                    output.view_box = Some(ParseViewBox(value));
                }
            }
            if output.content_node.is_none() && node.firstChild().is_some() {
                output.content_node = Some(node);
            }
            current = match Reference(node) {
                None => None,
                Some(reference) => {
                    // External resource documents need their own lifecycle
                    // and security owner. Do not reinterpret them as local
                    // patterns.
                    let fragment = LocalFragment(reference)?;
                    Some(ResolveFragment(node, fragment, stamp)?)
                }
            };
        }
        Some(output)
    }

    /// BuildPatternData + AsPaintRecord (layout_svg_resource_pattern.cc:
    /// 117-183, 224-268): the tile rectangle in the pattern's units, the
    /// viewBox and content units, and the content recorded once into the
    /// pattern record, at `opacity`.
    fn BuildPatternData(
        &self,
        target: LiveNode<'_>,
        opacity: f32,
        resolving: &mut HashSet<usize>,
        stamp: &mut ResourceInputStamp,
    ) -> Option<PaintShader> {
        let is_in_canvas_subtree = IsInCanvasSubtree(target);
        let attributes = self.CollectPatternAttributes(target, stamp)?;
        let object_bounding_box = attributes.object_bounding_box.unwrap_or(true);
        let viewport = if object_bounding_box {
            None
        } else {
            ViewportFor(target, stamp)
        };
        let length = |value: &Option<String>, default: &str, axis| {
            ParseLength(
                value.as_deref().unwrap_or(default),
                axis,
                object_bounding_box,
                viewport,
            )
        };
        let width = length(&attributes.width, "0", LengthAxis::Width)?;
        let height = length(&attributes.height, "0", LengthAxis::Height)?;
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return None;
        }
        let mut view_box = match attributes.view_box {
            Some(Some(view_box)) => Some(view_box),
            Some(None) => return None,
            None => None,
        };
        if let Some(view_box) = &mut view_box {
            if !ApplyPreserveAspectRatio(view_box, attributes.preserve_aspect_ratio.as_deref()) {
                return None;
            }
        }
        let commands = match attributes.content_node {
            Some(content) => match AsPaintRecord(content, resolving, stamp) {
                Ok(commands) => commands,
                Err(error) => {
                    if std::env::var_os("BROWSER_TRACE_SVG_PAINT_SERVER").is_some() {
                        eprintln!(
                            "unsupported SVG pattern content resource_id={} reason={error:?}",
                            target.Index() as u64 + 1
                        );
                    }
                    return None;
                }
            },
            None => Vec::new(),
        };
        Some(PaintShader {
            kind: PaintShaderKind::kPattern,
            is_in_canvas_subtree,
            resource_id: target.Index() as u64 + 1,
            tile_offset: Offset {
                x: length(&attributes.x, "0", LengthAxis::X)?,
                y: length(&attributes.y, "0", LengthAxis::Y)?,
            },
            tile_width: width,
            tile_height: height,
            unit_coordinates: object_bounding_box,
            object_bounding_box_coordinates: object_bounding_box,
            transform: attributes.transform.unwrap_or_default(),
            pattern: Some(Arc::new(SvgPatternData {
                commands,
                content_units_object_bounding_box: attributes
                    .content_object_bounding_box
                    .unwrap_or(false),
                view_box,
                content_transform: TransformMatrix::default(),
                opacity,
            })),
            ..PaintShader::default()
        })
    }
}

/// PatternAttributes (core/svg/pattern_attributes.h), collected along the
/// href chain. Transient; the recorded shader is what the pattern keeps.
#[derive(Default)]
struct PatternAttributes<'a> {
    object_bounding_box: Option<bool>,
    content_object_bounding_box: Option<bool>,
    transform: Option<TransformMatrix>,
    x: Option<String>,
    y: Option<String>,
    width: Option<String>,
    height: Option<String>,
    view_box: Option<Option<SvgViewBoxData>>,
    preserve_aspect_ratio: Option<String>,
    content_node: Option<LiveNode<'a>>,
}

// ---------------------------------------------------------------------------
// AsPaintRecord: the pattern content recorded into SvgPatternCommands
// (layout_svg_resource_pattern.cc:224-268 paints each content child through
// SVGObjectPainter::PaintResourceSubtree). Each element paints with its own
// live ComputedStyle; every paint value is converted where the recorder
// reads it.

#[derive(Clone, Copy, Debug)]
enum PatternContentError {
    ExternalUse,
    MissingUseTarget,
    RecursiveUse,
    UseStyleRequiresInstanceCascade,
    InvalidUseViewport,
    ImageResourceLifecycle,
    TextRequiresShaping,
    ClipRequiresResourceGraph,
    MaskRequiresResourceGraph,
    ReferenceFilterRequiresSurface,
    UnsupportedElement,
}

/// `filter` followed by -webkit-box-reflect, the operations PaintLayer's
/// FilterOperationsIncludingReflection() applies.
fn StyleFilters(style: &ComputedStyle) -> Vec<PaintFilterOperation> {
    let mut filters = values::Filters(style, style.Filter());
    values::AppendBoxReflection(style, &mut filters);
    filters
}

fn BlendMode(style: &ComputedStyle) -> PaintBlendMode {
    values::BlendValue(style.GetBlendMode())
}

fn HasBlend(style: &ComputedStyle) -> bool {
    BlendMode(style) != PaintBlendMode::kNormal
        || style.Isolation() == foundation::EIsolation::kIsolate
}

fn ContentFilters(style: &ComputedStyle) -> Result<Vec<PaintFilterOperation>, PatternContentError> {
    let filters = StyleFilters(style);
    for filter in &filters {
        if filter.r#type == PaintFilterType::kReference {
            if filter.reference_error.is_some()
                || filter.reference_graph.is_none()
                || filter
                    .reference_graph
                    .as_ref()
                    .is_some_and(|graph| graph.unsupported.is_some())
            {
                return Err(PatternContentError::ReferenceFilterRequiresSurface);
            }
        } else if filter.reference_graph.is_some() || filter.reference_error.is_some() {
            return Err(PatternContentError::ReferenceFilterRequiresSurface);
        }
    }
    Ok(filters)
}

fn PushFilters(output: &mut Vec<SvgPatternCommand>, filters: &[PaintFilterOperation]) -> usize {
    // Nested saveLayers restore from the inside out. Push the CSS list in
    // reverse so filters still execute in authored left-to-right order.
    for filter in filters.iter().rev() {
        if filter.r#type == PaintFilterType::kReference {
            output.push(SvgPatternCommand::SaveLayerReferenceFilter(Arc::new(
                SvgPatternReferenceFilter {
                    graph: Arc::clone(
                        filter
                            .reference_graph
                            .as_ref()
                            .expect("validated SVG reference filter graph"),
                    ),
                    reference: None,
                },
            )));
        } else {
            output.push(SvgPatternCommand::SaveLayerFilter(vec![filter.clone()]));
        }
    }
    filters.len()
}

fn ContentClip(style: &ComputedStyle) -> Result<Option<Arc<SvgClipPathGraph>>, PatternContentError> {
    let Some(clip) = values::clip_path_values::ComputeClipPath(style) else {
        return Ok(None);
    };
    if clip.reference_error.is_some() {
        return Err(PatternContentError::ClipRequiresResourceGraph);
    }
    clip.reference_graph
        .as_ref()
        .map(|graph| Some(Arc::clone(graph)))
        .ok_or(PatternContentError::ClipRequiresResourceGraph)
}

fn MaskLength(value: Option<&str>, default: &str) -> Option<SvgClipLength> {
    let value = value.unwrap_or(default).trim();
    if let Some(percent) = value.strip_suffix('%') {
        return percent
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| SvgClipLength {
                value: 0.0,
                percentage: v / 100.0,
            });
    }
    ParseLength(value, LengthAxis::Other, false, None).map(|value| SvgClipLength {
        value,
        percentage: 0.0,
    })
}

/// The content element's local `mask` (one SVG mask reference), recorded
/// as LayoutSVGResourceMasker::CreatePaintRecord would for this content.
fn ContentMask(
    node: LiveNode<'_>,
    style: &ComputedStyle,
    resolving: &mut HashSet<usize>,
    stamp: &mut ResourceInputStamp,
) -> Result<Option<Arc<SvgMaskGraph>>, PatternContentError> {
    let mask_images = values::Masks(style);
    if mask_images.is_empty() {
        return Ok(None);
    }
    if mask_images.len() != 1 {
        return Err(PatternContentError::MaskRequiresResourceGraph);
    }
    let reference = mask_images[0]
        .svg_reference
        .as_ref()
        .ok_or(PatternContentError::MaskRequiresResourceGraph)?;
    let id = reference.id.as_str();
    let target = ResolveFragmentInScope(node, reference.scope, id, stamp)
        .ok_or(PatternContentError::MaskRequiresResourceGraph)?;
    if !IsSVGElementNamed(target, "mask") || !resolving.insert(target.Index()) {
        return Err(PatternContentError::MaskRequiresResourceGraph);
    }
    stamp.Element(target);
    let units = |name: &str, default: SvgMaskUnits| match target.FastGetAttribute(name) {
        None => Some(default),
        Some("userSpaceOnUse") => Some(SvgMaskUnits::kUserSpaceOnUse),
        Some("objectBoundingBox") => Some(SvgMaskUnits::kObjectBoundingBox),
        Some(_) => None,
    };
    let result = (|| {
        let mask_units = units("maskUnits", SvgMaskUnits::kObjectBoundingBox)?;
        let content_units = units("maskContentUnits", SvgMaskUnits::kUserSpaceOnUse)?;
        let mode = RenderStyle(target).map_or(PaintMaskMode::kLuminance, |style| {
            match style.MaskType() {
                foundation::EMaskType::kAlpha => PaintMaskMode::kAlpha,
                foundation::EMaskType::kLuminance => PaintMaskMode::kLuminance,
            }
        });
        Some(SvgMaskGraph {
            id: id.to_string(),
            mask_units,
            content_units,
            x: MaskLength(target.FastGetAttribute("x"), "-10%")?,
            y: MaskLength(target.FastGetAttribute("y"), "-10%")?,
            width: MaskLength(target.FastGetAttribute("width"), "120%")?,
            height: MaskLength(target.FastGetAttribute("height"), "120%")?,
            mode,
            commands: AsPaintRecord(target, resolving, stamp).ok()?,
            content_transform: TransformMatrix::default(),
            resolved_clip: None,
            unsupported: None,
        })
    })();
    resolving.remove(&target.Index());
    result
        .map(|graph| Some(Arc::new(graph)))
        .ok_or(PatternContentError::MaskRequiresResourceGraph)
}

/// SVGViewportContainer's viewBox transform for a `<use>`d `<symbol>` or
/// `<svg>` (SVGFitToViewBox::ViewBoxToViewTransform).
fn ViewportTransform(node: LiveNode<'_>, width: f64, height: f64) -> Option<TransformMatrix> {
    let mut view_box = ParseViewBox(node.FastGetAttribute("viewBox")?)?;
    if !ApplyPreserveAspectRatio(&mut view_box, node.FastGetAttribute("preserveAspectRatio")) {
        return None;
    }
    let mut scale_x = width / view_box.width;
    let mut scale_y = height / view_box.height;
    let mut offset_x = 0.0;
    let mut offset_y = 0.0;
    if !view_box.preserve_none {
        let scale = if view_box.slice {
            scale_x.max(scale_y)
        } else {
            scale_x.min(scale_y)
        };
        scale_x = scale;
        scale_y = scale;
        let extra_x = width - view_box.width * scale;
        let extra_y = height - view_box.height * scale;
        offset_x = match view_box.align_x {
            -1 => 0.0,
            1 => extra_x,
            _ => extra_x * 0.5,
        };
        offset_y = match view_box.align_y {
            -1 => 0.0,
            1 => extra_y,
            _ => extra_y * 0.5,
        };
    }
    let mut scale = TransformMatrix::default();
    scale.values[0] = scale_x;
    scale.values[5] = scale_y;
    Some(Multiply(
        &Translation(offset_x, offset_y),
        &Multiply(&scale, &Translation(-view_box.x, -view_box.y)),
    ))
}

fn TextLength(token: &str) -> Option<SvgClipLength> {
    let token = token.trim();
    if let Some(value) = token.strip_suffix('%') {
        return value
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| SvgClipLength {
                value: 0.0,
                percentage: v / 100.0,
            });
    }
    token
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .map(|value| SvgClipLength {
            value,
            percentage: 0.0,
        })
}

fn TextLengthList(node: LiveNode<'_>, name: &str) -> Option<Vec<SvgClipLength>> {
    node.FastGetAttribute(name)
        .unwrap_or_default()
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|token| !token.is_empty())
        .map(TextLength)
        .collect()
}

fn TextNumberList(node: LiveNode<'_>, name: &str) -> Option<Vec<f64>> {
    node.FastGetAttribute(name)
        .unwrap_or_default()
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|token| !token.is_empty())
        .map(|token| token.parse::<f64>().ok().filter(|v| v.is_finite()))
        .collect()
}

/// The element's own text children, collapsed unless xml:space=preserve.
fn DirectText(node: LiveNode<'_>) -> String {
    let preserve = node.FastGetAttribute("xml:space") == Some("preserve");
    let mut text = String::new();
    let mut child = node.firstChild();
    while let Some(current) = child {
        if current.IsTextNode() {
            text.push_str(current.data());
        }
        child = current.nextSibling();
    }
    if preserve {
        text
    } else {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

/// SVGTextPathElement's path: the referenced `<path>` flattened in its own
/// transform (SVGTextPathElement::LayoutPath inputs).
fn TextPath(
    node: LiveNode<'_>,
    stamp: &mut ResourceInputStamp,
) -> Result<Option<SvgClipTextPath>, PatternContentError> {
    if node.LocalName() != "textPath" {
        return Ok(None);
    }
    let reference = Reference(node).ok_or(PatternContentError::TextRequiresShaping)?;
    let fragment = LocalFragment(reference).ok_or(PatternContentError::TextRequiresShaping)?;
    let target =
        ResolveFragment(node, fragment, stamp).ok_or(PatternContentError::TextRequiresShaping)?;
    if !IsSVGElementNamed(target, "path") {
        return Err(PatternContentError::TextRequiresShaping);
    }
    stamp.Element(target);
    let geometry = node
        .SVGTextPathLayoutPath()
        .ok_or(PatternContentError::TextRequiresShaping)?;
    if geometry.points.len() < 2 {
        return Err(PatternContentError::TextRequiresShaping);
    }
    let matrix = target
        .FastGetAttribute("transform")
        .and_then(ParseTransformList)
        .unwrap_or_default();
    Ok(Some(SvgClipTextPath {
        points: geometry
            .points
            .into_iter()
            .map(|point| MapPoint(&matrix, point))
            .collect(),
        start_offset: SvgClipLength {
            value: geometry.start_offset,
            percentage: 0.0,
        },
        reverse_direction: geometry.reverse_direction,
    }))
}

/// The SvgMarkerPrimitive paint values of `style` (SVGObjectPainter's fill
/// and stroke PaintFlags and the stroke data of SVGShapePainter).
fn Primitive(
    node: LiveNode<'_>,
    style: &ComputedStyle,
    shape: SvgShapeData,
    fill_even_odd: bool,
    transform: TransformMatrix,
    resolving: &mut HashSet<usize>,
    stamp: &mut ResourceInputStamp,
) -> SvgMarkerPrimitive {
    let fill_server = values::SvgFillReference(style)
        .as_deref()
        .and_then(|reference| {
            ResolveContentPaintServer(
                node,
                reference,
                style.FillOpacity(),
                style.ForceDark(),
                resolving,
                stamp,
            )
        });
    let stroke_server = values::SvgStrokeReference(style)
        .as_deref()
        .and_then(|reference| {
            ResolveContentPaintServer(
                node,
                reference,
                style.StrokeOpacity(),
                style.ForceDark(),
                resolving,
                stamp,
            )
        });
    SvgMarkerPrimitive {
        shape,
        fill: values::SvgFill(style),
        stroke: values::SvgStroke(style),
        fill_server,
        stroke_server,
        fill_server_reference_box: None,
        stroke_server_reference_box: None,
        stroke_width: values::SvgStrokeWidth(style),
        stroke_dash_array: values::SvgStrokeDashArray(style),
        stroke_dash_offset: values::SvgStrokeDashOffset(style),
        stroke_line_cap: values::SvgStrokeLineCapValue(style),
        stroke_line_join: values::SvgStrokeLineJoinValue(style),
        stroke_miter_limit: values::SvgStrokeMiterLimit(style),
        fill_even_odd,
        non_scaling_stroke: values::SvgNonScalingStroke(style),
        antialias: values::SvgShapeAntialias(style),
        apply_srgb_to_linear_color_filter: false,
        transform: Some(transform),
    }
}

/// The effect layers SVGObjectPainter / ScopedSVGPaintState open around one
/// content element (blend, opacity, filters, clip-path, mask), pushed in
/// order; returns how many Restores close them.
fn PushEffects(
    output: &mut Vec<SvgPatternCommand>,
    style: &ComputedStyle,
    node: LiveNode<'_>,
    resolving: &mut HashSet<usize>,
    stamp: &mut ResourceInputStamp,
) -> Result<usize, PatternContentError> {
    let filters = ContentFilters(style)?;
    let clip = ContentClip(style)?;
    let mask = ContentMask(node, style, resolving, stamp)?;
    let mut layers = 0;
    if HasBlend(style) {
        output.push(SvgPatternCommand::SaveLayerBlend(BlendMode(style)));
        layers += 1;
    }
    if style.Opacity() != 1.0 {
        output.push(SvgPatternCommand::SaveLayerOpacity(style.Opacity()));
        layers += 1;
    }
    layers += PushFilters(output, &filters);
    if let Some(clip) = clip {
        output.push(SvgPatternCommand::SaveLayerClip(clip));
        layers += 1;
    }
    if let Some(mask) = mask {
        output.push(SvgPatternCommand::SaveLayerMask(mask));
        layers += 1;
    }
    Ok(layers)
}

fn PopEffects(output: &mut Vec<SvgPatternCommand>, layers: usize) {
    for _ in 0..layers {
        output.push(SvgPatternCommand::Restore);
    }
}

fn UseLength(node: LiveNode<'_>, name: &str, axis: LengthAxis) -> Result<f64, PatternContentError> {
    node.FastGetAttribute(name)
        .map_or(Some(0.0), |value| ParseLength(value, axis, false, None))
        .ok_or(PatternContentError::InvalidUseViewport)
}

/// One content element painted into the record.
fn AppendContent(
    node: LiveNode<'_>,
    parent_transform: TransformMatrix,
    resolving: &mut HashSet<usize>,
    instances: &mut HashSet<usize>,
    output: &mut Vec<SvgPatternCommand>,
    instance_root: bool,
    stamp: &mut ResourceInputStamp,
) -> Result<(), PatternContentError> {
    if !node.IsSVGElement() {
        return Ok(());
    }
    stamp.Element(node);
    let style = RenderStyle(node);
    if style.is_some_and(|style| style.Display() == foundation::EDisplay::kNone) {
        return Ok(());
    }
    let local_transform = node
        .FastGetAttribute("transform")
        .and_then(ParseTransformList)
        .unwrap_or_default();
    let transform = Multiply(&parent_transform, &local_transform);
    let name = node.LocalName();
    if name == "use" {
        // SVGUseElement's instance tree: the target painted in the use's
        // x/y translation and, for a symbol or svg, its viewport.
        let reference = Reference(node).ok_or(PatternContentError::MissingUseTarget)?;
        let fragment = LocalFragment(reference).ok_or(PatternContentError::ExternalUse)?;
        let target = ResolveFragment(node, fragment, stamp)
            .ok_or(PatternContentError::MissingUseTarget)?;
        if !instances.insert(target.Index()) {
            return Err(PatternContentError::RecursiveUse);
        }
        stamp.Element(target);
        let use_style = style.ok_or(PatternContentError::UseStyleRequiresInstanceCascade)?;
        let target_style =
            RenderStyle(target).ok_or(PatternContentError::UseStyleRequiresInstanceCascade)?;
        // A translated SVGUseElement builds an instance style from the
        // corresponding element plus the <use> inheritance parent. Until
        // that StyleEngine entry exists, only reuse an already-equivalent
        // paint style; guessing which inherited field won would silently
        // change fill/stroke/currentColor.
        if layout_style::style::computed_style_base::ComputedStyleBase::FieldInvalidationDiff(
            use_style,
            target_style,
        ) != 0
        {
            instances.remove(&target.Index());
            return Err(PatternContentError::UseStyleRequiresInstanceCascade);
        }
        let x = UseLength(node, "x", LengthAxis::X)?;
        let y = UseLength(node, "y", LengthAxis::Y)?;
        let mut instance_transform = Multiply(&transform, &Translation(x, y));
        if matches!(target.LocalName(), "symbol" | "svg") && target.FastHasAttribute("viewBox") {
            let size = |name: &str, axis| {
                node.FastGetAttribute(name)
                    .or_else(|| target.FastGetAttribute(name))
                    .and_then(|value| ParseLength(value, axis, false, None))
                    .ok_or(PatternContentError::InvalidUseViewport)
            };
            let width = size("width", LengthAxis::Width)?;
            let height = size("height", LengthAxis::Height)?;
            if width <= 0.0 || height <= 0.0 {
                instances.remove(&target.Index());
                return Err(PatternContentError::InvalidUseViewport);
            }
            let viewport = ViewportTransform(target, width, height)
                .ok_or(PatternContentError::InvalidUseViewport)?;
            instance_transform = Multiply(&instance_transform, &viewport);
        }
        let result = AppendContent(
            target,
            instance_transform,
            resolving,
            instances,
            output,
            true,
            stamp,
        );
        instances.remove(&target.Index());
        return result;
    }
    if let Some(shape) = node.SVGShapeData() {
        // SVGShapePainter::Paint.
        let Some(style) = style else {
            return Ok(());
        };
        if style.Visibility() != foundation::EVisibility::kVisible {
            return Ok(());
        }
        let layers = PushEffects(output, style, node, resolving, stamp)?;
        let fill_even_odd = values::SvgFillEvenOdd(style);
        let primitive = Primitive(node, style, shape, fill_even_odd, transform, resolving, stamp);
        output.push(SvgPatternCommand::DrawShape(primitive));
        PopEffects(output, layers);
        return Ok(());
    }
    // Resource and definition elements inside the content do not render by
    // themselves.
    if matches!(name, "defs" | "pattern" | "linearGradient" | "radialGradient") {
        return Ok(());
    }
    match name {
        "image" => {
            // SVGImagePainter::Paint.
            let style = style.ok_or(PatternContentError::ImageResourceLifecycle)?;
            if style.Visibility() != foundation::EVisibility::kVisible {
                return Ok(());
            }
            let href = Reference(node).ok_or(PatternContentError::ImageResourceLifecycle)?;
            // Local fragments are graphics references, not image resource
            // fetches. They require the SVG use/instance lifecycle.
            if LocalFragment(href).is_some() {
                return Err(PatternContentError::ImageResourceLifecycle);
            }
            let resource = node.GetDocument().ImageResourceFor(href).map(|metadata| metadata.id);
            stamp.Image(href, resource);
            let resource_id = resource
                .filter(|id| *id != 0)
                .ok_or(PatternContentError::ImageResourceLifecycle)?;
            let image_length = |name: &str, axis, default: Option<f64>| {
                node.FastGetAttribute(name)
                    .map_or(default, |value| ParseLength(value, axis, false, None))
                    .ok_or(PatternContentError::ImageResourceLifecycle)
            };
            let x = image_length("x", LengthAxis::X, Some(0.0))?;
            let y = image_length("y", LengthAxis::Y, Some(0.0))?;
            let width = image_length("width", LengthAxis::Width, None)?;
            let height = image_length("height", LengthAxis::Height, None)?;
            if ![x, y, width, height].iter().all(|value| value.is_finite())
                || width <= 0.0
                || height <= 0.0
            {
                return Err(PatternContentError::ImageResourceLifecycle);
            }
            let mut aspect = SvgViewBoxData::default();
            if !ApplyPreserveAspectRatio(&mut aspect, node.FastGetAttribute("preserveAspectRatio"))
            {
                return Err(PatternContentError::ImageResourceLifecycle);
            }
            let layers = PushEffects(output, style, node, resolving, stamp)?;
            output.push(SvgPatternCommand::DrawImage(SvgPatternImage {
                resource_id,
                image_interpolation_quality: style.GetInterpolationQuality(),
                dynamic_range_limit: *style.GetDynamicRangeLimit(),
                destination_offset: Offset { x, y },
                destination_width: width,
                destination_height: height,
                preserve_none: aspect.preserve_none,
                align_x: aspect.align_x,
                align_y: aspect.align_y,
                slice: aspect.slice,
                transform,
                color_scheme_flags_is_normal: style.ColorSchemeFlagsIsNormal(),
                used_dark_color_scheme: matches!(
                    style.UsedColorScheme(),
                    layout_style::style::color_scheme::mojom::blink::ColorScheme::kDark
                ),
                ..SvgPatternImage::default()
            }));
            PopEffects(output, layers);
            return Ok(());
        }
        "text" | "tspan" | "textPath" | "g" | "svg" | "symbol" | "a" | "switch" => {}
        _ => return Err(PatternContentError::UnsupportedElement),
    }
    // SVGContainerPainter::Paint, and the text content of a text element.
    if let Some(style) = style {
        if !instance_root && style.Display() == foundation::EDisplay::kNone
            || style.Visibility() != foundation::EVisibility::kVisible
        {
            return Ok(());
        }
    }
    let layers = match style {
        Some(style) => PushEffects(output, style, node, resolving, stamp)?,
        None => 0,
    };
    if matches!(name, "text" | "tspan" | "textPath") {
        let text = DirectText(node);
        if !text.is_empty() {
            let style = style.ok_or(PatternContentError::TextRequiresShaping)?;
            let font = style.GetFontDescription();
            let mut font_families = Vec::new();
            let mut family = font.Family() as *const font_engine::FontFamily;
            while let Some(current) = unsafe { family.as_ref() } {
                if !current.FamilyName().empty() {
                    font_families.push(current.FamilyName().Utf8());
                }
                family = current.Next();
            }
            let zoom = f64::from(style.EffectiveZoom());
            let unzoom = |value: f32| {
                if zoom > 0.0 {
                    f64::from(value) / zoom
                } else {
                    f64::from(value)
                }
            };
            let anchor = match style.TextAnchor() {
                foundation::ETextAnchor::kMiddle => SvgClipTextAnchor::kMiddle,
                foundation::ETextAnchor::kEnd => SvgClipTextAnchor::kEnd,
                _ => SvgClipTextAnchor::kStart,
            };
            let text = SvgClipText {
                text,
                x: TextLengthList(node, "x").ok_or(PatternContentError::TextRequiresShaping)?,
                y: TextLengthList(node, "y").ok_or(PatternContentError::TextRequiresShaping)?,
                dx: TextLengthList(node, "dx").ok_or(PatternContentError::TextRequiresShaping)?,
                dy: TextLengthList(node, "dy").ok_or(PatternContentError::TextRequiresShaping)?,
                rotate: TextNumberList(node, "rotate")
                    .ok_or(PatternContentError::TextRequiresShaping)?,
                font_families,
                font_size: f64::from(font.SpecifiedSize()),
                font_weight: f64::from(font.Weight().ToFloat()),
                italic: font.Style().ToFloat() != 0.0,
                letter_spacing: unzoom(font.LetterSpacing()),
                word_spacing: unzoom(font.WordSpacing()),
                rtl: style.Direction() == foundation::TextDirection::kRtl,
                language: style.Locale().Utf8(),
                anchor,
                text_path: TextPath(node, stamp)?,
            };
            let paint = Primitive(
                node,
                style,
                SvgShapeData::default(),
                false,
                transform,
                resolving,
                stamp,
            );
            output.push(SvgPatternCommand::DrawText(SvgPatternText {
                text,
                paint,
                reset_cursor: name == "text",
            }));
        }
    }
    let mut child = node.firstChild();
    while let Some(current) = child {
        AppendContent(current, transform, resolving, instances, output, false, stamp)?;
        child = current.nextSibling();
    }
    PopEffects(output, layers);
    Ok(())
}

/// The content element's children recorded in paint order.
fn AsPaintRecord(
    root: LiveNode<'_>,
    resolving: &mut HashSet<usize>,
    stamp: &mut ResourceInputStamp,
) -> Result<Vec<SvgPatternCommand>, PatternContentError> {
    let mut output = Vec::new();
    let mut instances = HashSet::new();
    let mut child = root.firstChild();
    while let Some(current) = child {
        AppendContent(
            current,
            TransformMatrix::default(),
            resolving,
            &mut instances,
            &mut output,
            false,
            stamp,
        )?;
        child = current.nextSibling();
    }
    Ok(output)
}

impl Deref for LayoutSVGResourcePattern {
    type Target = LayoutSVGResourcePaintServer;
    fn deref(&self) -> &Self::Target {
        &self.server
    }
}
impl DerefMut for LayoutSVGResourcePattern {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.server
    }
}
impl Traceable for LayoutSVGResourcePattern {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.server.Trace(visitor)
    }
}
impl foundation::DowncastFrom<LayoutObject> for LayoutSVGResourcePattern {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.RuntimeClass() == LayoutObjectClass::SvgResourcePattern
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGResourcePattern, server) == 0);
