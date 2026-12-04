//! LayoutSVGResourcePaintServer, the base of the gradient and pattern
//! resources. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/layout/svg/layout_svg_resource_paint_server.{h,cc}.
//!
//! Besides the class, this module holds what both paint servers share when
//! they build their display payloads from the live DOM: the SVG attribute
//! parsers of their SVGAnimated* properties, the SVGLengthContext viewport
//! walk, the href chain helpers of SVGURIReference, the incoming-reference
//! walk of SVGGradientElement::InvalidateDependentGradients /
//! SVGPatternElement::InvalidateDependentPatterns, and the registration of
//! every input a collection reads (see `ResourceInputStamp`).
#![allow(non_snake_case)]
use crate::layout_svg_resource_container::LayoutSVGResourceContainer;
use foundation::{Traceable, Visitor};
use layout_base::internal::layout_input::LiveNode;
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::paint_input::PaintShader;
use layout_style::style::computed_style::ComputedStyle;
use paint_input_types::layout_input::{Offset, SvgViewBoxData, TransformMatrix};
use std::cell::Cell;
use std::collections::HashSet;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

type ResourceScope = layout_style::style::reference_clip_path_operation::SvgClipResourceScope;

#[repr(C)]
pub struct LayoutSVGResourcePaintServer {
    resource: LayoutSVGResourceContainer,
    is_invalidating_dependents: Cell<bool>,
    // Bumped whenever this server's collected attributes are rebuilt.
    attributes_generation: Cell<u64>,
    // The last collection resolved a userSpaceOnUse length against its
    // viewport.
    viewport_dependent: Cell<bool>,
}
impl LayoutSVGResourcePaintServer {
    pub(crate) fn new(
        element: Option<layout_base::internal::layout_object_factory_set::DOMNode>,
        class: LayoutObjectClass,
    ) -> Self {
        assert!(class.IsSVGPaintServer());
        let resource = LayoutSVGResourceContainer::new(element);
        resource.SetRuntimeClass(class);
        Self {
            resource,
            is_invalidating_dependents: Cell::new(false),
            attributes_generation: Cell::new(0),
            viewport_dependent: Cell::new(false),
        }
    }

    /// ApplyShader (layout_svg_resource_paint_server.h:35-41): the shader
    /// `client` paints with over `reference_box` at `opacity`, shared by
    /// `Arc` from the most-derived resource's per-client cache. The caller
    /// resolved this server through `SVGResources::GetPaintServer`, which ran
    /// FindCycle.
    pub fn ShaderFor(
        &self,
        client: &LayoutObject,
        reference_box: foundation::gfx::RectF,
        opacity: f32,
    ) -> Option<Arc<PaintShader>> {
        let object: &LayoutObject = self;
        match self.RuntimeClass() {
            LayoutObjectClass::SvgResourcePattern => crate::layout_svg_resource_container::Downcast::<
                crate::layout_svg_resource_pattern::LayoutSVGResourcePattern,
            >(object)
            .ShaderFor(client, reference_box, opacity),
            LayoutObjectClass::SvgResourceLinearGradient
            | LayoutObjectClass::SvgResourceRadialGradient => {
                crate::layout_svg_resource_container::Downcast::<
                    crate::layout_svg_resource_gradient::LayoutSVGResourceGradient,
                >(object)
                .ShaderFor(client, reference_box, opacity)
            }
            other => panic!("{other:?} is not an SVG paint server"),
        }
    }

    /// The most-derived IsChildAllowed override (gradient.cc:174-180;
    /// pattern: LayoutSVGContainer's).
    pub fn IsChildAllowed(
        &self,
        child: *mut LayoutObject,
        style: &layout_style::style::computed_style::ComputedStyle,
    ) -> bool {
        let object: &LayoutObject = self;
        if self.RuntimeClass() == LayoutObjectClass::SvgResourcePattern {
            return crate::layout_svg_resource_container::Downcast::<
                crate::layout_svg_resource_pattern::LayoutSVGResourcePattern,
            >(object)
            .IsChildAllowed(child, style);
        }
        crate::layout_svg_resource_container::Downcast::<
            crate::layout_svg_resource_gradient::LayoutSVGResourceGradient,
        >(object)
        .IsChildAllowed(child, style)
    }

    // Incoming href references (SVGElement::NotifyIncomingReferences).

    /// SVGGradientElement::InvalidateDependentGradients /
    /// SVGPatternElement::InvalidateDependentPatterns
    /// (svg_gradient_element.cc:140-146, svg_pattern_element.cc:162-168):
    /// every paint server whose collection read this element (the href
    /// chain, an embedded server) recollects, via InvalidateGradient /
    /// InvalidatePattern -> LayoutSVGResourceContainer::InvalidateCache. The
    /// references live on the DOM (SVGElement::AddReferenceTo), registered
    /// by each collection (`ResourceInputStamp`).
    pub(crate) fn InvalidateDependentServers(&self) {
        if self.is_invalidating_dependents.replace(true) {
            // An href cycle reaches this server again.
            return;
        }
        if let Some(node) = self.GetNode() {
            let document = node.GetDocument();
            for dependent in document.SVGIncomingReferences(node.Id()) {
                let Some(index) = document.FindNodeById(dependent) else {
                    continue;
                };
                let live = document.LiveNodeAt(index);
                let Some(object) = (unsafe {
                    layout_base::internal::layout_object::LayoutObjectFromNode(live).as_ref()
                }) else {
                    continue;
                };
                if object.RuntimeClass().IsSVGPaintServer() {
                    crate::layout_svg_resource_container::Downcast::<LayoutSVGResourceContainer>(
                        object,
                    )
                    .InvalidateCache();
                }
            }
        }
        self.is_invalidating_dependents.set(false);
    }

    /// Whether the last collection resolved a length against the
    /// viewport (SVGLengthContext): the container's UpdateSVGLayout reports
    /// viewport dependence, so a viewport change drops the cache
    /// (layout_svg_resource_container.cc:84-89).
    pub(crate) fn HasViewportDependence(&self) -> bool {
        self.viewport_dependent.get()
    }
    pub(crate) fn SetViewportDependence(&self, dependent: bool) {
        self.viewport_dependent.set(dependent);
    }

    pub(crate) fn AttributesGeneration(&self) -> u64 {
        self.attributes_generation.get()
    }
    pub(crate) fn BumpAttributesGeneration(&self) {
        self.attributes_generation
            .set(self.attributes_generation.get().wrapping_add(1));
    }
}
impl Deref for LayoutSVGResourcePaintServer {
    type Target = LayoutSVGResourceContainer;
    fn deref(&self) -> &Self::Target {
        &self.resource
    }
}
impl DerefMut for LayoutSVGResourcePaintServer {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.resource
    }
}
impl Traceable for LayoutSVGResourcePaintServer {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.resource.Trace(visitor)
    }
}
impl foundation::DowncastFrom<LayoutObject> for LayoutSVGResourcePaintServer {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.RuntimeClass().IsSVGPaintServer()
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGResourcePaintServer, resource) == 0);

// ---------------------------------------------------------------------------
// Input registration.
//
// Chromium invalidates a paint server's collected attributes from the DOM:
// SVGGradientElement::SvgAttributeChanged / ChildrenChanged,
// SVGStopElement::DidRecalcStyle and SVGPatternElement::SvgAttributeChanged
// call InvalidateGradient / InvalidatePattern ->
// LayoutSVGResourceContainer::InvalidateCache, and an element the collection
// reads outside the resource (an href chain, a use / textPath target, a
// nested paint server) notifies it through SVGElement's incoming references
// (AddReferenceTo / NotifyIncomingReferences, svg_element.cc:1040-1100) or
// its IdTargetObserver (SVGURIReference::ObserveTarget). Those DOM
// notifications reach this LayoutObject as routed SVG resource
// invalidations (dom_node svg_tree_scope_resources); each collection
// registers what it read here, so the cached attributes stay valid until
// one of them arrives (should_collect_*_attributes_).

pub(crate) struct ResourceInputStamp {
    // The resource element whose collection reads the inputs.
    owner: Option<(usize, u64)>,
    // The collection resolved a userSpaceOnUse length against its viewport
    // (SVGLengthContext); a viewport change relayouts the container
    // (LayoutSVGResourceContainer::UpdateSVGLayout).
    pub(crate) viewport_dependent: bool,
}

impl ResourceInputStamp {
    /// A collection for the resource element `owner`. Its previous outgoing
    /// references are dropped first (SVGGradientElement::
    /// ClearResourceReferences before BuildPendingResource,
    /// svg_gradient_element.cc:76-90).
    pub(crate) fn new(owner: LiveNode<'_>) -> Self {
        owner.GetDocument().ClearSVGReferences(owner.Id());
        Self {
            owner: Some((owner.Index(), owner.Id())),
            viewport_dependent: false,
        }
    }

    /// Whether `node` is the owner or inside it: such changes reach the
    /// owner through its ancestor chain, not through a reference.
    fn IsOwnContent(&self, node: LiveNode<'_>) -> bool {
        let Some((owner, _)) = self.owner else {
            return true;
        };
        let mut current = Some(node);
        while let Some(ancestor) = current {
            if ancestor.Index() == owner {
                return true;
            }
            current = ancestor.parentNode();
        }
        false
    }

    /// The element's attributes, style and children were read
    /// (SVGElement::AddReferenceTo for an element outside the resource).
    pub(crate) fn Element(&mut self, node: LiveNode<'_>) {
        if self.IsOwnContent(node) {
            return;
        }
        let (_, owner) = self.owner.expect("own content covers a stamp without owner");
        node.GetDocument().AddSVGReference(owner, node.Id());
    }
    /// `from`'s IRI `fragment`, in `scope` (else `from`'s own tree scope),
    /// resolved to `target` (SVGURIReference::ObserveTarget).
    pub(crate) fn Target(
        &mut self,
        from: LiveNode<'_>,
        scope: Option<ResourceScope>,
        fragment: &str,
        target: Option<LiveNode<'_>>,
    ) {
        let Some((_, owner)) = self.owner else {
            return;
        };
        let scope = scope.unwrap_or_else(|| from.SVGResourceScope());
        from.GetDocument()
            .ObserveSVGResourceTarget(owner, scope, fragment);
        if let Some(target) = target {
            self.Element(target);
        }
    }
    /// The image resource for `source` was read. Its completion reaches the
    /// owner through the image element (LayoutSVGImage::ImageChanged ->
    /// MarkForLayoutAndParentResourceInvalidation).
    pub(crate) fn Image(&mut self, _source: &str, _resource: Option<u64>) {}
    /// A nested paint server's collected attributes were embedded
    /// (InvalidateDependentGradients / InvalidateDependentPatterns reach the
    /// owner through the incoming reference).
    pub(crate) fn Server(&mut self, node: LiveNode<'_>, _generation: u64) {
        self.Element(node);
    }
}

// ---------------------------------------------------------------------------
// Shared DOM readers (ported from the gradient and pattern sections of
// style/svg_paint_server.rs, which this class replaces).

/// The element's live ComputedStyle, excluding a getComputedStyle cache in
/// display:none, which is not a render resource
/// (ComputedStyle::NullifyEnsured / SVGResource::ResourceContainer).
pub(crate) fn RenderStyle<'a>(node: LiveNode<'a>) -> Option<&'a ComputedStyle> {
    node.GetComputedStyle()
        .filter(|style| !style.IsEnsuredInDisplayNone())
}

pub(crate) fn IsSVGElementNamed(node: LiveNode<'_>, local_name: &str) -> bool {
    node.IsSVGElement() && node.LocalName() == local_name
}

/// A local IRI's fragment (`#id`); None for an external or empty one.
pub(crate) fn LocalFragment(reference: &str) -> Option<&str> {
    reference.strip_prefix('#').filter(|id| !id.is_empty())
}

/// SVGURIReference::href (`href`, then `xlink:href`).
pub(crate) fn Reference(node: LiveNode<'_>) -> Option<&str> {
    node.FastGetAttribute("href")
        .or_else(|| node.FastGetAttribute("xlink:href"))
        .map(str::trim)
}

/// SVGURIReference::TargetElementFromIRIString in the element's
/// OriginatingTreeScope, recorded in `stamp`.
pub(crate) fn ResolveFragment<'a>(
    node: LiveNode<'a>,
    fragment: &str,
    stamp: &mut ResourceInputStamp,
) -> Option<LiveNode<'a>> {
    let target = node.SVGResourceTarget(node.SVGResourceScope(), fragment);
    stamp.Target(node, None, fragment, target);
    target
}

/// A reference resolved in the explicit `scope` it was bound to (a mask
/// layer's SVGResource scope), recorded in `stamp`.
pub(crate) fn ResolveFragmentInScope<'a>(
    node: LiveNode<'a>,
    scope: ResourceScope,
    fragment: &str,
    stamp: &mut ResourceInputStamp,
) -> Option<LiveNode<'a>> {
    let target = node.SVGResourceTarget(scope, fragment);
    stamp.Target(node, Some(scope), fragment, target);
    target
}

/// The element `node`'s href names, in its tree scope.
pub(crate) fn ReferencedElement<'a>(
    node: LiveNode<'a>,
    stamp: &mut ResourceInputStamp,
) -> Option<LiveNode<'a>> {
    let fragment = LocalFragment(Reference(node)?)?;
    ResolveFragment(node, fragment, stamp)
}

pub(crate) fn Attribute(node: LiveNode<'_>, name: &str) -> Option<String> {
    node.FastGetAttribute(name).map(str::to_owned)
}

/// Element::IsInCanvasSubtree.
pub(crate) fn IsInCanvasSubtree(node: LiveNode<'_>) -> bool {
    let document = node.GetDocument();
    let mut ancestor = document.FlatTreeParentElement(node.Index());
    while let Some(index) = ancestor {
        if document.LiveNodeAt(index).IsHTMLElement("canvas") {
            return true;
        }
        ancestor = document.FlatTreeParentElement(index);
    }
    false
}

/// SVGTransformList parsing of `gradientTransform`, `patternTransform` and
/// `transform`.
pub(crate) fn ParseTransformList(value: &str) -> Option<TransformMatrix> {
    type Affine = [f64; 6];
    let multiply = |left: Affine, right: Affine| {
        [
            left[0] * right[0] + left[2] * right[1],
            left[1] * right[0] + left[3] * right[1],
            left[0] * right[2] + left[2] * right[3],
            left[1] * right[2] + left[3] * right[3],
            left[0] * right[4] + left[2] * right[5] + left[4],
            left[1] * right[4] + left[3] * right[5] + left[5],
        ]
    };
    let operation = |name: &str, arguments: &[f64]| -> Option<Affine> {
        match name.to_ascii_lowercase().as_str() {
            "matrix" if arguments.len() == 6 => arguments.try_into().ok(),
            "translate" if (1..=2).contains(&arguments.len()) => Some([
                1.0,
                0.0,
                0.0,
                1.0,
                arguments[0],
                arguments.get(1).copied().unwrap_or(0.0),
            ]),
            "scale" if (1..=2).contains(&arguments.len()) => Some([
                arguments[0],
                0.0,
                0.0,
                arguments.get(1).copied().unwrap_or(arguments[0]),
                0.0,
                0.0,
            ]),
            "rotate" if arguments.len() == 1 || arguments.len() == 3 => {
                let angle = arguments[0].to_radians();
                let rotation = [
                    angle.cos(),
                    angle.sin(),
                    -angle.sin(),
                    angle.cos(),
                    0.0,
                    0.0,
                ];
                if arguments.len() == 1 {
                    Some(rotation)
                } else {
                    let center = [1.0, 0.0, 0.0, 1.0, arguments[1], arguments[2]];
                    let inverse_center = [1.0, 0.0, 0.0, 1.0, -arguments[1], -arguments[2]];
                    Some(multiply(multiply(center, rotation), inverse_center))
                }
            }
            "skewx" if arguments.len() == 1 => {
                Some([1.0, 0.0, arguments[0].to_radians().tan(), 1.0, 0.0, 0.0])
            }
            "skewy" if arguments.len() == 1 => {
                Some([1.0, arguments[0].to_radians().tan(), 0.0, 1.0, 0.0, 0.0])
            }
            _ => None,
        }
    };
    let mut result = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut rest = value.trim();
    let mut count = 0;
    while !rest.is_empty() {
        let open = rest.find('(')?;
        let close = rest[open + 1..].find(')')? + open + 1;
        let name = rest[..open].trim();
        let arguments = rest[open + 1..close]
            .split(|character: char| character == ',' || character.is_ascii_whitespace())
            .filter(|argument| !argument.is_empty())
            .map(str::parse::<f64>)
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        result = multiply(result, operation(name, &arguments)?);
        count += 1;
        rest = rest[close + 1..].trim_start_matches(|character: char| {
            character == ',' || character.is_ascii_whitespace()
        });
    }
    if count == 0 {
        return None;
    }
    let mut matrix = TransformMatrix::default();
    matrix.values[0] = result[0];
    matrix.values[1] = result[1];
    matrix.values[4] = result[2];
    matrix.values[5] = result[3];
    matrix.values[12] = result[4];
    matrix.values[13] = result[5];
    Some(matrix)
}

pub(crate) fn Multiply(left: &TransformMatrix, right: &TransformMatrix) -> TransformMatrix {
    let mut output = TransformMatrix::default();
    for column in 0..4 {
        for row in 0..4 {
            output.values[column * 4 + row] = (0..4)
                .map(|index| left.values[index * 4 + row] * right.values[column * 4 + index])
                .sum();
        }
    }
    output
}

pub(crate) fn Translation(x: f64, y: f64) -> TransformMatrix {
    let mut output = TransformMatrix::default();
    output.values[12] = x;
    output.values[13] = y;
    output
}

pub(crate) fn MapPoint(matrix: &TransformMatrix, point: Offset) -> Offset {
    Offset {
        x: matrix.values[0] * point.x + matrix.values[4] * point.y + matrix.values[12],
        y: matrix.values[1] * point.x + matrix.values[5] * point.y + matrix.values[13],
    }
}

/// SVGLengthContext's axis for a length attribute.
#[derive(Clone, Copy)]
pub(crate) enum LengthAxis {
    X,
    Y,
    Width,
    Height,
    Other,
}

/// SVGLengthContext::DetermineViewport for the element: the nearest `<svg>`
/// with a viewBox or a width and height, read live and recorded.
pub(crate) fn ViewportFor(
    node: LiveNode<'_>,
    stamp: &mut ResourceInputStamp,
) -> Option<(f64, f64, f64, f64)> {
    let mut current = node;
    loop {
        if IsSVGElementNamed(current, "svg") {
            stamp.viewport_dependent = true;
            if let Some(value) = current.FastGetAttribute("viewBox") {
                let values = value
                    .split(|character: char| character.is_ascii_whitespace() || character == ',')
                    .filter(|part| !part.is_empty())
                    .map(str::parse::<f64>)
                    .collect::<Result<Vec<_>, _>>()
                    .ok()?;
                if values.len() == 4 && values[2] > 0.0 && values[3] > 0.0 {
                    return Some((values[0], values[1], values[2], values[3]));
                }
            }
            let width = current.FastGetAttribute("width")?.parse::<f64>().ok()?;
            let height = current.FastGetAttribute("height")?.parse::<f64>().ok()?;
            if width > 0.0 && height > 0.0 {
                return Some((0.0, 0.0, width, height));
            }
        }
        current = current.parentNode()?;
    }
}

/// SVGLengthContext::ResolveValue for one authored SVGLength in user space
/// (`object_bounding_box` false, `viewport` its viewport) or as a bounding
/// box fraction.
pub(crate) fn ParseLength(
    value: &str,
    axis: LengthAxis,
    object_bounding_box: bool,
    viewport: Option<(f64, f64, f64, f64)>,
) -> Option<f64> {
    let value = value.trim();
    if let Some(percent) = value.strip_suffix('%') {
        let ratio = percent.trim().parse::<f64>().ok()? / 100.0;
        if object_bounding_box {
            return Some(ratio);
        }
        let (x, y, width, height) = viewport?;
        return Some(match axis {
            LengthAxis::X => x + ratio * width,
            LengthAxis::Y => y + ratio * height,
            LengthAxis::Width => ratio * width,
            LengthAxis::Height => ratio * height,
            LengthAxis::Other => ratio * width.hypot(height) / 2.0_f64.sqrt(),
        });
    }
    let (number, scale) = [
        ("px", 1.0),
        ("in", 96.0),
        ("cm", 96.0 / 2.54),
        ("mm", 96.0 / 25.4),
        ("pt", 96.0 / 72.0),
        ("pc", 16.0),
    ]
    .into_iter()
    .find_map(|(suffix, scale)| value.strip_suffix(suffix).map(|number| (number, scale)))
    .unwrap_or((value, 1.0));
    let number = number.trim().parse::<f64>().ok()? * scale;
    (!object_bounding_box || scale == 1.0 && !value.ends_with("px")).then_some(number)
}

/// SVGFitToViewBox::viewBox parsing.
pub(crate) fn ParseViewBox(value: &str) -> Option<SvgViewBoxData> {
    let values = value
        .split(|character: char| character.is_ascii_whitespace() || character == ',')
        .filter(|part| !part.is_empty())
        .map(str::parse::<f64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if values.len() != 4
        || !values.iter().all(|value| value.is_finite())
        || values[2] <= 0.0
        || values[3] <= 0.0
    {
        return None;
    }
    Some(SvgViewBoxData {
        x: values[0],
        y: values[1],
        width: values[2],
        height: values[3],
        ..SvgViewBoxData::default()
    })
}

/// SVGPreserveAspectRatio parsing into `view_box`; false when invalid.
pub(crate) fn ApplyPreserveAspectRatio(view_box: &mut SvgViewBoxData, value: Option<&str>) -> bool {
    let Some(value) = value else { return true };
    let parts = value.split_ascii_whitespace().collect::<Vec<_>>();
    let mut index = usize::from(parts.first() == Some(&"defer"));
    if index >= parts.len() {
        return false;
    }
    let align = parts[index];
    index += 1;
    if align == "none" {
        view_box.preserve_none = true;
    } else {
        let bytes = align.as_bytes();
        if bytes.len() != 8 || bytes[0] != b'x' || bytes[4] != b'Y' {
            return false;
        }
        view_box.align_x = match &bytes[1..4] {
            b"Min" => -1,
            b"Mid" => 0,
            b"Max" => 1,
            _ => return false,
        };
        view_box.align_y = match &bytes[5..8] {
            b"Min" => -1,
            b"Mid" => 0,
            b"Max" => 1,
            _ => return false,
        };
    }
    if index < parts.len() {
        view_box.slice = match parts[index] {
            "meet" => false,
            "slice" => true,
            _ => return false,
        };
        index += 1;
    }
    index == parts.len()
}

/// SVGObjectPainter installs resource shaders on PaintFlags, whose alpha is
/// quantized through an eight-bit channel. Keep that quirk on the shader
/// path only; solid fallback colors retain their float opacity.
pub(crate) fn QuantizedPaintServerOpacity(opacity: f32) -> f32 {
    (opacity.clamp(0.0, 1.0) * 255.0).round() / 255.0
}

/// A paint server referenced from inside recorded resource content (a shape
/// in pattern or mask content painting `fill: url(#id)`): SVGObjectPainter::
/// PreparePaint -> SVGResources::GetPaintServer -> ApplyShader for the
/// content LayoutObject. The content is recorded into the outer resource's
/// display payload, so the shader is owned by that payload; `resolving`
/// carries the resources being recorded and breaks reference cycles, as
/// FindCycle does for the outer client.
pub(crate) fn ResolveContentPaintServer(
    node: LiveNode<'_>,
    reference: &str,
    opacity: f32,
    using_force_dark: bool,
    resolving: &mut HashSet<usize>,
    stamp: &mut ResourceInputStamp,
) -> Option<PaintShader> {
    let opacity = QuantizedPaintServerOpacity(opacity);
    let target = ResolveFragment(node, LocalFragment(reference)?, stamp)?;
    if !resolving.insert(target.Index()) {
        return None;
    }
    // Gradient and pattern clients require an attached resource container
    // (SVGResource::ResourceContainer).
    let result = unsafe { layout_base::internal::layout_object::LayoutObjectFromNode(target).as_ref() }
        .filter(|object| object.IsSVGResourceContainer() && object.RuntimeClass().IsSVGPaintServer())
        .and_then(|object| match object.RuntimeClass() {
            LayoutObjectClass::SvgResourcePattern => crate::layout_svg_resource_container::Downcast::<
                crate::layout_svg_resource_pattern::LayoutSVGResourcePattern,
            >(object)
            .BuildPatternShader(opacity, resolving, stamp),
            _ => {
                let gradient = crate::layout_svg_resource_container::Downcast::<
                    crate::layout_svg_resource_gradient::LayoutSVGResourceGradient,
                >(object);
                stamp.Server(target, gradient.EnsureAttributes());
                gradient
                    .BaseShader()
                    .map(|base| {
                        gradient.ShaderWithPaint(
                            &base,
                            opacity,
                            using_force_dark && gradient.ResourceForceDark(),
                        )
                    })
            }
        });
    resolving.remove(&target.Index());
    result
}
