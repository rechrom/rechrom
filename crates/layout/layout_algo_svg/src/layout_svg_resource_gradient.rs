//! LayoutSVGResourceGradient, the shared base of the linear and radial
//! gradient resources. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/layout/svg/layout_svg_resource_gradient.{h,cc}, with the attribute
//! collection of core/svg/svg_gradient_element.cc
//! (CollectCommonAttributes, the href chain) and
//! svg_{linear,radial}_gradient_element.cc (CollectGradientAttributes).
//!
//! The gradient collects its attributes once from the live DOM (attributes_,
//! should_collect_gradient_attributes_), builds the backend-neutral
//! PaintShader (the cc PaintShader of BuildGradient) and shares it by `Arc`
//! with every client through gradient_map_. Ported from the gradient section
//! of style/svg_paint_server.rs, which Phase LD R2 deletes.
#![allow(non_snake_case)]
use crate::layout_svg_resource_container::{kPaintInvalidation, SVGResourceClientKey};
use crate::layout_svg_resource_paint_server::{
    Attribute, IsInCanvasSubtree, IsSVGElementNamed, LayoutSVGResourcePaintServer,
    ParseTransformList, QuantizedPaintServerOpacity, ReferencedElement, RenderStyle,
    ResourceInputStamp, ViewportFor,
};
use foundation::{Traceable, Visitor};
use layout_base::internal::layout_input::LiveNode;
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::paint_input::PaintShader;
use layout_style::style::computed_style::ComputedStyle;
use paint_input_types::layout_input::TransformMatrix;
use paint_input_types::paint_input::{
    PaintColorInterpolationSpace, PaintColorStop, PaintShaderKind, PaintSpreadMethod,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

/// GradientAttributes (core/svg/gradient_attributes.h) with the
/// LinearGradientAttributes / RadialGradientAttributes lengths: the first
/// specified value of each attribute along the href chain. Transient; the
/// resolved shader is what the gradient keeps.
#[derive(Default)]
pub(crate) struct GradientAttributes {
    pub(crate) spread: Option<PaintSpreadMethod>,
    pub(crate) object_bounding_box: Option<bool>,
    pub(crate) transform: Option<TransformMatrix>,
    pub(crate) stops: Option<Arc<Vec<PaintColorStop>>>,
    pub(crate) x1: Option<String>,
    pub(crate) y1: Option<String>,
    pub(crate) x2: Option<String>,
    pub(crate) y2: Option<String>,
    pub(crate) cx: Option<String>,
    pub(crate) cy: Option<String>,
    pub(crate) radius: Option<String>,
    pub(crate) fx: Option<String>,
    pub(crate) fy: Option<String>,
    pub(crate) focal_radius: Option<String>,
}

/// attributes_ (gradient.h:69-70) as the client-independent shader built
/// from them, with the inputs it was collected from. None `base`: the
/// gradient paints nothing (no stops, invalid lengths).
struct CollectedGradient {
    stamp: ResourceInputStamp,
    base: Option<Arc<PaintShader>>,
}

/// One gradient_map_ entry: the shader `client` paints with. It differs
/// from the base only in the client's paint opacity (PaintFlags alpha) and
/// the dark-mode stop filtering its AutoDarkMode enables.
struct GradientMapEntry {
    opacity: u32,
    apply_dark_mode: bool,
    shader: Arc<PaintShader>,
}

#[repr(C)]
pub struct LayoutSVGResourceGradient {
    server: LayoutSVGResourcePaintServer,
    // attributes_ + should_collect_gradient_attributes_ (gradient.h:69-71):
    // None means the attributes must be collected again.
    attributes: RefCell<Option<CollectedGradient>>,
    // gradient_map_ (gradient.h:72-74): the per-client gradient, shared by
    // `Arc`. Filled after SVGResources::GetPaintServer ran FindCycle.
    gradient_map: RefCell<HashMap<SVGResourceClientKey, GradientMapEntry>>,
}
impl LayoutSVGResourceGradient {
    pub(crate) fn new(
        element: Option<layout_base::internal::layout_object_factory_set::DOMNode>,
        class: LayoutObjectClass,
    ) -> Self {
        assert!(matches!(
            class,
            LayoutObjectClass::SvgResourceLinearGradient
                | LayoutObjectClass::SvgResourceRadialGradient
        ));
        Self {
            server: LayoutSVGResourcePaintServer::new(element, class),
            attributes: RefCell::new(None),
            gradient_map: RefCell::new(HashMap::new()),
        }
    }

    /// layout_svg_resource_gradient.cc:81-87.
    pub fn RemoveAllClientsFromCache(&self) {
        self.gradient_map.borrow_mut().clear();
        // should_collect_gradient_attributes_ = true.
        *self.attributes.borrow_mut() = None;
        // To<SVGGradientElement>(*GetElement()).InvalidateDependentGradients().
        self.InvalidateDependentServers();
        self.MarkAllClientsForInvalidation(kPaintInvalidation);
    }

    /// layout_svg_resource_gradient.cc:89-98.
    pub fn RemoveClientFromCache(&self, client: SVGResourceClientKey) -> bool {
        self.gradient_map.borrow_mut().remove(&client).is_some()
    }

    /// ApplyShader (layout_svg_resource_gradient.cc:145-172): the gradient
    /// for `client`, from gradient_map_ or built once (GetGradientData,
    /// cc:100-143). The reference box maps objectBoundingBox units at paint
    /// (PaintShader::unit_coordinates), so the entry depends on the client
    /// only through its paint opacity and AutoDarkMode.
    pub fn ShaderFor(
        &self,
        client: &LayoutObject,
        _reference_box: foundation::gfx::RectF,
        opacity: f32,
    ) -> Option<Arc<PaintShader>> {
        let key = SVGResourceClientKey::ForElement(client)?;
        self.EnsureAttributes();
        let opacity = QuantizedPaintServerOpacity(opacity);
        // ApplyShader enables dark-mode stop filtering only when the
        // AutoDarkMode supplied by the client and the resource element's own
        // ComputedStyle both enable ForceDark.
        let apply_dark_mode = client.StyleRef().ForceDark() && self.ResourceForceDark();
        if let Some(entry) = self.gradient_map.borrow().get(&key) {
            if entry.opacity == opacity.to_bits() && entry.apply_dark_mode == apply_dark_mode {
                return Some(Arc::clone(&entry.shader));
            }
        }
        let base = self.BaseShader()?;
        let shader = if opacity == 1.0 && !apply_dark_mode {
            base
        } else {
            Arc::new(self.ShaderWithPaint(&base, opacity, apply_dark_mode))
        };
        self.gradient_map.borrow_mut().insert(
            key,
            GradientMapEntry {
                opacity: opacity.to_bits(),
                apply_dark_mode,
                shader: Arc::clone(&shader),
            },
        );
        Some(shader)
    }

    /// layout_svg_resource_gradient.cc:174-180.
    pub fn IsChildAllowed(&self, child: *mut LayoutObject, _style: &ComputedStyle) -> bool {
        unsafe { child.as_ref() }.is_some_and(|child| {
            child.IsSVGResourceContainer() && child.RuntimeClass().IsSVGPaintServer()
        })
    }

    // Attribute collection.

    /// The `should_collect_gradient_attributes_` check of GetGradientData
    /// (cc:105-110): collect again when invalidated, or when an input the
    /// last collection read changed (see `ResourceInputStamp`). Returns the
    /// collection generation.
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
            let mut trace = browser_tracing::span("layout", "LayoutSVGResourceGradient.Collect");
            let mut stamp = ResourceInputStamp::default();
            let base = self.BuildGradientData(node, &mut stamp).map(Arc::new);
            trace.set("built", base.is_some() as u8 as f64);
            *self.attributes.borrow_mut() = Some(CollectedGradient { stamp, base });
            self.gradient_map.borrow_mut().clear();
            self.BumpAttributesGeneration();
        }
        self.AttributesGeneration()
    }

    /// The client-independent shader of the last collection.
    pub(crate) fn BaseShader(&self) -> Option<Arc<PaintShader>> {
        self.attributes
            .borrow()
            .as_ref()
            .and_then(|collected| collected.base.clone())
    }

    /// The resource element's own ForceDark (ApplyShader, cc:160-166).
    pub(crate) fn ResourceForceDark(&self) -> bool {
        self.GetNode()
            .and_then(RenderStyle)
            .is_some_and(ComputedStyle::ForceDark)
    }

    /// `base` painted at `opacity` (the PaintFlags alpha SVGObjectPainter
    /// applies over the shader) with the dark-mode stop filter.
    pub(crate) fn ShaderWithPaint(
        &self,
        base: &PaintShader,
        opacity: f32,
        apply_dark_mode: bool,
    ) -> PaintShader {
        let mut output = base.clone();
        for stop in &mut output.stops {
            stop.color.alpha *= opacity;
            stop.source_components[3] *= opacity;
        }
        output.apply_dark_mode = apply_dark_mode;
        output
    }

    /// SVGGradientElement::CollectCommonAttributes over the href chain plus
    /// the subclass CollectGradientAttributes (svg_gradient_element.cc,
    /// svg_linear_gradient_element.cc:96-160,
    /// svg_radial_gradient_element.cc:110-190): the first element of the
    /// chain that specifies an attribute supplies it; stops come from the
    /// first element with stop children. Each element read after this one
    /// registers this gradient as an incoming href reference.
    fn CollectGradientAttributes(
        &self,
        start: LiveNode<'_>,
        kind: PaintShaderKind,
        stamp: &mut ResourceInputStamp,
    ) -> GradientAttributes {
        let mut output = GradientAttributes::default();
        let mut visited = HashSet::new();
        let mut current = Some(start);
        while let Some(node) = current {
            if !visited.insert(node.Index()) {
                break;
            }
            let linear = IsSVGElementNamed(node, "linearGradient");
            let radial = IsSVGElementNamed(node, "radialGradient");
            if !linear && !radial {
                break;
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
            if output.spread.is_none() {
                output.spread = node.FastGetAttribute("spreadMethod").map(|value| match value {
                    "reflect" => PaintSpreadMethod::kReflect,
                    "repeat" => PaintSpreadMethod::kRepeat,
                    _ => PaintSpreadMethod::kPad,
                });
            }
            if output.object_bounding_box.is_none() {
                output.object_bounding_box = node
                    .FastGetAttribute("gradientUnits")
                    .map(|value| value != "userSpaceOnUse");
            }
            if output.transform.is_none() {
                output.transform = node
                    .FastGetAttribute("gradientTransform")
                    .and_then(ParseTransformList);
            }
            if output.stops.is_none() {
                output.stops = Stops(node, stamp);
            }
            if kind == PaintShaderKind::kLinearGradient && linear {
                crate::layout_svg_resource_linear_gradient::CollectGradientAttributes(
                    node,
                    &mut output,
                );
            }
            if kind == PaintShaderKind::kRadialGradient && radial {
                crate::layout_svg_resource_radial_gradient::CollectGradientAttributes(
                    node,
                    &mut output,
                );
            }
            current = ReferencedElement(node, stamp);
        }
        output
    }

    /// BuildGradientData + the subclass BuildGradient
    /// (layout_svg_resource_gradient.cc:100-143,
    /// layout_svg_resource_linear_gradient.cc:58-74,
    /// layout_svg_resource_radial_gradient.cc:69-90), before the client's
    /// paint opacity: the PaintShader in the gradient's own units.
    fn BuildGradientData(
        &self,
        target: LiveNode<'_>,
        stamp: &mut ResourceInputStamp,
    ) -> Option<PaintShader> {
        let kind = match self.RuntimeClass() {
            LayoutObjectClass::SvgResourceLinearGradient => PaintShaderKind::kLinearGradient,
            LayoutObjectClass::SvgResourceRadialGradient => PaintShaderKind::kRadialGradient,
            other => panic!("{other:?} is not an SVG gradient"),
        };
        let is_in_canvas_subtree = IsInCanvasSubtree(target);
        let attributes = self.CollectGradientAttributes(target, kind, stamp);
        let object_bounding_box = attributes.object_bounding_box.unwrap_or(true);
        let viewport = if object_bounding_box {
            None
        } else {
            ViewportFor(target, stamp)
        };
        let raw_stops = attributes.stops.clone()?;
        let mut output = PaintShader {
            kind,
            is_in_canvas_subtree,
            apply_dark_mode: false,
            spread: attributes.spread.unwrap_or(PaintSpreadMethod::kPad),
            stops: raw_stops.as_ref().clone(),
            svg_context_stops: Some(raw_stops),
            unit_coordinates: object_bounding_box,
            object_bounding_box_coordinates: object_bounding_box,
            transform: attributes.transform.unwrap_or_default(),
            // Source: layout_svg_resource_linear_gradient.cc:68-73 and
            // layout_svg_resource_radial_gradient.cc:81-87. SVG paint-server
            // gradients interpolate unpremultiplied colors; this is distinct
            // from CSS generated-image gradients. In particular, an opaque
            // color stop fading to the same transparent color must only
            // uncover the existing backdrop, not darken it through
            // premultiplied RGB interpolation.
            interpolate_premultiplied: false,
            ..PaintShader::default()
        };
        match kind {
            PaintShaderKind::kLinearGradient => {
                crate::layout_svg_resource_linear_gradient::BuildGradient(
                    &attributes,
                    object_bounding_box,
                    viewport,
                    &mut output,
                )?
            }
            _ => crate::layout_svg_resource_radial_gradient::BuildGradient(
                &attributes,
                object_bounding_box,
                viewport,
                &mut output,
            )?,
        }
        Some(output)
    }
}

/// SVGGradientElement::BuildStops (svg_gradient_element.cc:150-180): the
/// stop children's offsets (clamped monotonic) and their computed
/// stop-color * stop-opacity. None without stops, or when a stop has no
/// computed style yet.
fn Stops(gradient: LiveNode<'_>, stamp: &mut ResourceInputStamp) -> Option<Arc<Vec<PaintColorStop>>> {
    let mut result = Vec::new();
    let mut previous = 0.0_f64;
    let mut child = gradient.firstChild();
    while let Some(stop) = child {
        child = stop.nextSibling();
        if !IsSVGElementNamed(stop, "stop") {
            continue;
        }
        stamp.Element(stop);
        let offset = Attribute(stop, "offset")
            .as_deref()
            .and_then(ParseOffset)
            .unwrap_or(0.0)
            .clamp(previous, 1.0);
        previous = offset;
        let computed_style = RenderStyle(stop)?;
        let resolved = computed_style.StopColor().Resolve(
            computed_style.GetCurrentColor(None),
            computed_style.UsedColorScheme(),
            None,
        );
        let (red, green, blue) = resolved.ToSRGB();
        let color = paint_input_types::layout_input_types::Color {
            red,
            green,
            blue,
            alpha: resolved.Alpha() * computed_style.StopOpacity(),
        };
        result.push(PaintColorStop {
            offset,
            color,
            source_color_space: PaintColorInterpolationSpace::kSRGB,
            source_components: [red, green, blue, color.alpha],
            missing_components: 0,
            offset_length: 0.0,
            is_hint: false,
        });
    }
    (!result.is_empty()).then(|| Arc::new(result))
}

/// SVGStopElement offset (a number or a percentage).
fn ParseOffset(value: &str) -> Option<f64> {
    let value = value.trim();
    if let Some(percent) = value.strip_suffix('%') {
        return percent
            .trim()
            .parse::<f64>()
            .ok()
            .map(|value| value / 100.0);
    }
    value.parse::<f64>().ok()
}

impl Deref for LayoutSVGResourceGradient {
    type Target = LayoutSVGResourcePaintServer;
    fn deref(&self) -> &Self::Target {
        &self.server
    }
}
impl DerefMut for LayoutSVGResourceGradient {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.server
    }
}
impl Traceable for LayoutSVGResourceGradient {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.server.Trace(visitor)
    }
}
impl foundation::DowncastFrom<LayoutObject> for LayoutSVGResourceGradient {
    fn AllowFrom(object: &LayoutObject) -> bool {
        matches!(
            object.RuntimeClass(),
            LayoutObjectClass::SvgResourceLinearGradient
                | LayoutObjectClass::SvgResourceRadialGradient
        )
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGResourceGradient, server) == 0);
