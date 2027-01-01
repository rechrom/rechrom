//! The core/svg element interfaces (idl/svg_*_element.idl): the interface
//! of each SVG element by its local name (Blink's SVGElementFactory over
//! svg_tag_names.json5, which selects the element's C++ class and so its
//! WrapperTypeInfo), their inheritance, and the native members of the
//! generated element interfaces over the live `dom::Document`: the
//! animated properties (SVGElement::className, SVGURIReference::href,
//! SVGAElement::svgTarget, SVGFitToViewBox::viewBox and the elements'
//! SVGAnimatedLength geometry attributes), each the element's one
//! property object in the Window's store (`svg_types`, through
//! `NodeBindingHost::SVGAnimatedProperty`).

use dom::persistent_document::{DOMNamespace, DOMNodeType};
use dom::Document;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use webapi_bindings::idl::{FromHostResult, IDLException, IDLResult};

use crate::idl::*;
use crate::node_binding::NodeBinding;
use crate::svg_types::{SVGAnimatedPropertyKind, SVGLengthInitial};

/// Specialized wrappers can be omitted independently of SVG rendering.
pub const AVAILABLE: bool = foundation::WEB_MODULES.api.svg_dom;

/// svg_tag_names.json5 at the pinned revision: each SVG element's local
/// name and the JS interface of the class SVGElementFactory creates for it
/// (`interfaceName`, else `SVG` + the name's first letter upper-cased +
/// `Element`, with Blink's name_utilities spellings). `animateColor` and
/// unknown names are SVGUnknownElement, whose JS interface is SVGElement
/// (`fallbackJSInterfaceName`).
const SVG_TAG_INTERFACES: &[(&str, &str)] = &[
    ("a", "SVGAElement"),
    ("animate", "SVGAnimateElement"),
    ("animateMotion", "SVGAnimateMotionElement"),
    ("animateTransform", "SVGAnimateTransformElement"),
    ("set", "SVGSetElement"),
    ("circle", "SVGCircleElement"),
    ("clipPath", "SVGClipPathElement"),
    ("defs", "SVGDefsElement"),
    ("desc", "SVGDescElement"),
    ("ellipse", "SVGEllipseElement"),
    ("feBlend", "SVGFEBlendElement"),
    ("feColorMatrix", "SVGFEColorMatrixElement"),
    ("feComponentTransfer", "SVGFEComponentTransferElement"),
    ("feComposite", "SVGFECompositeElement"),
    ("feConvolveMatrix", "SVGFEConvolveMatrixElement"),
    ("feDiffuseLighting", "SVGFEDiffuseLightingElement"),
    ("feDisplacementMap", "SVGFEDisplacementMapElement"),
    ("feDistantLight", "SVGFEDistantLightElement"),
    ("feDropShadow", "SVGFEDropShadowElement"),
    ("feFlood", "SVGFEFloodElement"),
    ("feFuncA", "SVGFEFuncAElement"),
    ("feFuncB", "SVGFEFuncBElement"),
    ("feFuncG", "SVGFEFuncGElement"),
    ("feFuncR", "SVGFEFuncRElement"),
    ("feGaussianBlur", "SVGFEGaussianBlurElement"),
    ("feImage", "SVGFEImageElement"),
    ("feMerge", "SVGFEMergeElement"),
    ("feMergeNode", "SVGFEMergeNodeElement"),
    ("feMorphology", "SVGFEMorphologyElement"),
    ("feOffset", "SVGFEOffsetElement"),
    ("fePointLight", "SVGFEPointLightElement"),
    ("feSpecularLighting", "SVGFESpecularLightingElement"),
    ("feSpotLight", "SVGFESpotLightElement"),
    ("feTile", "SVGFETileElement"),
    ("feTurbulence", "SVGFETurbulenceElement"),
    ("filter", "SVGFilterElement"),
    ("foreignObject", "SVGForeignObjectElement"),
    ("g", "SVGGElement"),
    ("image", "SVGImageElement"),
    ("line", "SVGLineElement"),
    ("linearGradient", "SVGLinearGradientElement"),
    ("marker", "SVGMarkerElement"),
    ("mask", "SVGMaskElement"),
    ("metadata", "SVGMetadataElement"),
    ("mpath", "SVGMPathElement"),
    ("path", "SVGPathElement"),
    ("pattern", "SVGPatternElement"),
    ("polygon", "SVGPolygonElement"),
    ("polyline", "SVGPolylineElement"),
    ("radialGradient", "SVGRadialGradientElement"),
    ("rect", "SVGRectElement"),
    ("script", "SVGScriptElement"),
    ("stop", "SVGStopElement"),
    ("style", "SVGStyleElement"),
    ("svg", "SVGSVGElement"),
    ("switch", "SVGSwitchElement"),
    ("symbol", "SVGSymbolElement"),
    ("text", "SVGTextElement"),
    ("textPath", "SVGTextPathElement"),
    ("title", "SVGTitleElement"),
    ("tspan", "SVGTSpanElement"),
    ("use", "SVGUseElement"),
    ("view", "SVGViewElement"),
];

/// The parent interface of each SVG element interface (each
/// idl/svg_*_element.idl's inheritance); SVGElement's parent, Element,
/// is not an SVG interface.
const SVG_INTERFACE_PARENTS: &[(&str, &str)] = &[
    ("SVGGraphicsElement", "SVGElement"),
    ("SVGGeometryElement", "SVGGraphicsElement"),
    ("SVGAnimationElement", "SVGElement"),
    ("SVGComponentTransferFunctionElement", "SVGElement"),
    ("SVGGradientElement", "SVGElement"),
    ("SVGTextContentElement", "SVGGraphicsElement"),
    ("SVGTextPositioningElement", "SVGTextContentElement"),
    ("SVGAElement", "SVGGraphicsElement"),
    ("SVGAnimateElement", "SVGAnimationElement"),
    ("SVGAnimateMotionElement", "SVGAnimationElement"),
    ("SVGAnimateTransformElement", "SVGAnimationElement"),
    ("SVGSetElement", "SVGAnimationElement"),
    ("SVGCircleElement", "SVGGeometryElement"),
    ("SVGClipPathElement", "SVGElement"),
    ("SVGDefsElement", "SVGGraphicsElement"),
    ("SVGDescElement", "SVGElement"),
    ("SVGEllipseElement", "SVGGeometryElement"),
    ("SVGFEBlendElement", "SVGElement"),
    ("SVGFEColorMatrixElement", "SVGElement"),
    ("SVGFEComponentTransferElement", "SVGElement"),
    ("SVGFECompositeElement", "SVGElement"),
    ("SVGFEConvolveMatrixElement", "SVGElement"),
    ("SVGFEDiffuseLightingElement", "SVGElement"),
    ("SVGFEDisplacementMapElement", "SVGElement"),
    ("SVGFEDistantLightElement", "SVGElement"),
    ("SVGFEDropShadowElement", "SVGElement"),
    ("SVGFEFloodElement", "SVGElement"),
    ("SVGFEFuncAElement", "SVGComponentTransferFunctionElement"),
    ("SVGFEFuncBElement", "SVGComponentTransferFunctionElement"),
    ("SVGFEFuncGElement", "SVGComponentTransferFunctionElement"),
    ("SVGFEFuncRElement", "SVGComponentTransferFunctionElement"),
    ("SVGFEGaussianBlurElement", "SVGElement"),
    ("SVGFEImageElement", "SVGElement"),
    ("SVGFEMergeElement", "SVGElement"),
    ("SVGFEMergeNodeElement", "SVGElement"),
    ("SVGFEMorphologyElement", "SVGElement"),
    ("SVGFEOffsetElement", "SVGElement"),
    ("SVGFEPointLightElement", "SVGElement"),
    ("SVGFESpecularLightingElement", "SVGElement"),
    ("SVGFESpotLightElement", "SVGElement"),
    ("SVGFETileElement", "SVGElement"),
    ("SVGFETurbulenceElement", "SVGElement"),
    ("SVGFilterElement", "SVGElement"),
    ("SVGForeignObjectElement", "SVGGraphicsElement"),
    ("SVGGElement", "SVGGraphicsElement"),
    ("SVGImageElement", "SVGGraphicsElement"),
    ("SVGLineElement", "SVGGeometryElement"),
    ("SVGLinearGradientElement", "SVGGradientElement"),
    ("SVGMarkerElement", "SVGElement"),
    ("SVGMaskElement", "SVGElement"),
    ("SVGMetadataElement", "SVGElement"),
    ("SVGMPathElement", "SVGElement"),
    ("SVGPathElement", "SVGGeometryElement"),
    ("SVGPatternElement", "SVGElement"),
    ("SVGPolygonElement", "SVGGeometryElement"),
    ("SVGPolylineElement", "SVGGeometryElement"),
    ("SVGRadialGradientElement", "SVGGradientElement"),
    ("SVGRectElement", "SVGGeometryElement"),
    ("SVGScriptElement", "SVGElement"),
    ("SVGStopElement", "SVGElement"),
    ("SVGStyleElement", "SVGElement"),
    ("SVGSVGElement", "SVGGraphicsElement"),
    ("SVGSwitchElement", "SVGGraphicsElement"),
    ("SVGSymbolElement", "SVGGraphicsElement"),
    ("SVGTextElement", "SVGTextPositioningElement"),
    ("SVGTextPathElement", "SVGTextContentElement"),
    ("SVGTitleElement", "SVGElement"),
    ("SVGTSpanElement", "SVGTextPositioningElement"),
    ("SVGUseElement", "SVGGraphicsElement"),
    ("SVGViewElement", "SVGElement"),
];

/// The JS interface of an SVG element with local name `local_name`
/// (SVGElementFactory::Create's class; SVGUnknownElement is SVGElement).
pub fn SVGInterfaceName(local_name: &str) -> &'static str {
    SVG_TAG_INTERFACES
        .iter()
        .find(|(name, _)| *name == local_name)
        .map_or("SVGElement", |(_, interface)| *interface)
}

/// Whether interface `interface` is `actual` or one of its ancestors among
/// the SVG element interfaces.
fn InheritsSVGInterface(actual: &str, interface: &str) -> bool {
    let mut current = actual;
    loop {
        if current == interface {
            return true;
        }
        match SVG_INTERFACE_PARENTS.iter().find(|(name, _)| *name == current) {
            Some((_, parent)) => current = parent,
            None => return false,
        }
    }
}

/// Whether `interface` is one of the SVG element interfaces.
pub fn IsSVGElementInterface(interface: &str) -> bool {
    interface == "SVGElement" || SVG_INTERFACE_PARENTS.iter().any(|(name, _)| *name == interface)
}

/// Whether node `index` implements SVG element interface `interface`: an
/// SVG-namespace element whose class is `interface` or derives from it.
pub fn Implements(document: &Document, index: usize, interface: &str) -> bool {
    let node = document.Node(index);
    node.Type() == DOMNodeType::kElement
        && node.Namespace() == DOMNamespace::kSVG
        && InheritsSVGInterface(SVGInterfaceName(node.Name()), interface)
}

impl NodeBinding<'_> {
    /// The receiver's animated property `kind` over `attribute`, through
    /// the facade's port (the element's one property object).
    fn AnimatedProperty(
        &self,
        attribute: &'static str,
        kind: SVGAnimatedPropertyKind,
    ) -> IDLResult<HostObjectRef> {
        ObjectOf(self.host.SVGAnimatedProperty(self.receiver, attribute, kind))
    }

    /// SVGURIReference::href (svg_uri_reference.cc: the element's
    /// SVGAnimatedHref).
    fn Href(&self) -> IDLResult<HostObjectRef> {
        self.AnimatedProperty("href", SVGAnimatedPropertyKind::Href)
    }

    /// SVGFitToViewBox::viewBox (svg_fit_to_view_box.cc: the element's
    /// SVGAnimatedRect over `viewBox`).
    fn ViewBox(&self) -> IDLResult<HostObjectRef> {
        self.AnimatedProperty("viewBox", SVGAnimatedPropertyKind::Rect)
    }

    /// An SVGAnimatedLength over `attribute` whose initial value is
    /// unitless zero (SVGLength::Initial::kUnitlessZero).
    fn Length(&self, attribute: &'static str) -> IDLResult<HostObjectRef> {
        self.AnimatedProperty(
            attribute,
            SVGAnimatedPropertyKind::Length(SVGLengthInitial::UnitlessZero),
        )
    }
}

fn ObjectOf(result: HostResult) -> IDLResult<HostObjectRef> {
    match FromHostResult(result)? {
        HostValue::Object(object) => Ok(object),
        _ => Err(IDLException::TypeError("Illegal invocation".into())),
    }
}

// cpp: third_party/blink/renderer/core/svg/svg_element.cc (class_name_,
// the SVGAnimatedString over `class`).
impl SVGElementImpl for NodeBinding<'_> {
    fn className(&self) -> IDLResult<HostObjectRef> {
        self.AnimatedProperty("class", SVGAnimatedPropertyKind::String)
    }
}

// cpp: third_party/blink/renderer/core/svg/svg_a_element.cc (svg_target_
// over `target`; SVGURIReference).
impl SVGAElementImpl for NodeBinding<'_> {
    fn svgTarget(&self) -> IDLResult<HostObjectRef> {
        self.AnimatedProperty("target", SVGAnimatedPropertyKind::String)
    }
    fn href(&self) -> IDLResult<HostObjectRef> {
        self.Href()
    }
}

// cpp: third_party/blink/renderer/core/svg/svg_svg_element.cc (x_, y_:
// kUnitlessZero; width_, height_: kPercent100; SVGFitToViewBox).
impl SVGSVGElementImpl for NodeBinding<'_> {
    // cpp: svg_svg_element.idl:48-50, svg_svg_element.cc:454-464.
    fn createSVGPoint(&mut self) -> IDLResult<HostObjectRef> {
        ObjectOf(self.host.CreateSVGPoint(0.0, 0.0))
    }
    fn createSVGRect(&mut self) -> IDLResult<HostObjectRef> {
        ObjectOf(self.host.CreateSVGRect())
    }

    fn x(&self) -> IDLResult<HostObjectRef> {
        self.Length("x")
    }
    fn y(&self) -> IDLResult<HostObjectRef> {
        self.Length("y")
    }
    fn width(&self) -> IDLResult<HostObjectRef> {
        self.AnimatedProperty(
            "width",
            SVGAnimatedPropertyKind::Length(SVGLengthInitial::Percent100),
        )
    }
    fn height(&self) -> IDLResult<HostObjectRef> {
        self.AnimatedProperty(
            "height",
            SVGAnimatedPropertyKind::Length(SVGLengthInitial::Percent100),
        )
    }
    fn viewBox(&self) -> IDLResult<HostObjectRef> {
        self.ViewBox()
    }
}

// cpp: third_party/blink/renderer/core/svg/svg_rect_element.cc
impl SVGRectElementImpl for NodeBinding<'_> {
    fn x(&self) -> IDLResult<HostObjectRef> {
        self.Length("x")
    }
    fn y(&self) -> IDLResult<HostObjectRef> {
        self.Length("y")
    }
    fn width(&self) -> IDLResult<HostObjectRef> {
        self.Length("width")
    }
    fn height(&self) -> IDLResult<HostObjectRef> {
        self.Length("height")
    }
    fn rx(&self) -> IDLResult<HostObjectRef> {
        self.Length("rx")
    }
    fn ry(&self) -> IDLResult<HostObjectRef> {
        self.Length("ry")
    }
}

// cpp: third_party/blink/renderer/core/svg/svg_circle_element.cc
impl SVGCircleElementImpl for NodeBinding<'_> {
    fn cx(&self) -> IDLResult<HostObjectRef> {
        self.Length("cx")
    }
    fn cy(&self) -> IDLResult<HostObjectRef> {
        self.Length("cy")
    }
    fn r(&self) -> IDLResult<HostObjectRef> {
        self.Length("r")
    }
}

// cpp: third_party/blink/renderer/core/svg/svg_ellipse_element.cc
impl SVGEllipseElementImpl for NodeBinding<'_> {
    fn cx(&self) -> IDLResult<HostObjectRef> {
        self.Length("cx")
    }
    fn cy(&self) -> IDLResult<HostObjectRef> {
        self.Length("cy")
    }
    fn rx(&self) -> IDLResult<HostObjectRef> {
        self.Length("rx")
    }
    fn ry(&self) -> IDLResult<HostObjectRef> {
        self.Length("ry")
    }
}

// cpp: third_party/blink/renderer/core/svg/svg_line_element.cc
impl SVGLineElementImpl for NodeBinding<'_> {
    fn x1(&self) -> IDLResult<HostObjectRef> {
        self.Length("x1")
    }
    fn y1(&self) -> IDLResult<HostObjectRef> {
        self.Length("y1")
    }
    fn x2(&self) -> IDLResult<HostObjectRef> {
        self.Length("x2")
    }
    fn y2(&self) -> IDLResult<HostObjectRef> {
        self.Length("y2")
    }
}

// cpp: third_party/blink/renderer/core/svg/svg_image_element.cc
impl SVGImageElementImpl for NodeBinding<'_> {
    fn x(&self) -> IDLResult<HostObjectRef> {
        self.Length("x")
    }
    fn y(&self) -> IDLResult<HostObjectRef> {
        self.Length("y")
    }
    fn width(&self) -> IDLResult<HostObjectRef> {
        self.Length("width")
    }
    fn height(&self) -> IDLResult<HostObjectRef> {
        self.Length("height")
    }
    fn href(&self) -> IDLResult<HostObjectRef> {
        self.Href()
    }
}

// cpp: third_party/blink/renderer/core/svg/svg_use_element.cc
impl SVGUseElementImpl for NodeBinding<'_> {
    fn x(&self) -> IDLResult<HostObjectRef> {
        self.Length("x")
    }
    fn y(&self) -> IDLResult<HostObjectRef> {
        self.Length("y")
    }
    fn width(&self) -> IDLResult<HostObjectRef> {
        self.Length("width")
    }
    fn height(&self) -> IDLResult<HostObjectRef> {
        self.Length("height")
    }
    fn href(&self) -> IDLResult<HostObjectRef> {
        self.Href()
    }
}

// cpp: third_party/blink/renderer/core/svg/svg_foreign_object_element.cc
impl SVGForeignObjectElementImpl for NodeBinding<'_> {
    fn x(&self) -> IDLResult<HostObjectRef> {
        self.Length("x")
    }
    fn y(&self) -> IDLResult<HostObjectRef> {
        self.Length("y")
    }
    fn width(&self) -> IDLResult<HostObjectRef> {
        self.Length("width")
    }
    fn height(&self) -> IDLResult<HostObjectRef> {
        self.Length("height")
    }
}

// SVGURIReference::href of the other referencing elements.
impl SVGGradientElementImpl for NodeBinding<'_> {
    fn href(&self) -> IDLResult<HostObjectRef> {
        self.Href()
    }
}
impl SVGFilterElementImpl for NodeBinding<'_> {
    fn href(&self) -> IDLResult<HostObjectRef> {
        self.Href()
    }
}
impl SVGFEImageElementImpl for NodeBinding<'_> {
    fn href(&self) -> IDLResult<HostObjectRef> {
        self.Href()
    }
}
impl SVGTextPathElementImpl for NodeBinding<'_> {
    fn href(&self) -> IDLResult<HostObjectRef> {
        self.Href()
    }
}
impl SVGMPathElementImpl for NodeBinding<'_> {
    fn href(&self) -> IDLResult<HostObjectRef> {
        self.Href()
    }
}
impl SVGScriptElementImpl for NodeBinding<'_> {
    fn href(&self) -> IDLResult<HostObjectRef> {
        self.Href()
    }
}
impl SVGPatternElementImpl for NodeBinding<'_> {
    fn href(&self) -> IDLResult<HostObjectRef> {
        self.Href()
    }
    fn viewBox(&self) -> IDLResult<HostObjectRef> {
        self.ViewBox()
    }
}

// SVGFitToViewBox::viewBox of the other viewport-establishing elements.
impl SVGSymbolElementImpl for NodeBinding<'_> {
    fn viewBox(&self) -> IDLResult<HostObjectRef> {
        self.ViewBox()
    }
}
impl SVGMarkerElementImpl for NodeBinding<'_> {
    fn viewBox(&self) -> IDLResult<HostObjectRef> {
        self.ViewBox()
    }
}
impl SVGViewElementImpl for NodeBinding<'_> {
    fn viewBox(&self) -> IDLResult<HostObjectRef> {
        self.ViewBox()
    }
}

/// Dispatch `member` of SVG element interface `interface` (which declares
/// it natively) on `binding`. `None` for an interface without native
/// members here (SVGGeometryElement's are `node_binding`'s).
pub(crate) fn DispatchSVGElementInterface(
    binding: &mut NodeBinding<'_>,
    interface: &str,
    operation: webapi_bindings::idl::IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    match interface {
        "SVGElement" => DispatchSVGElement(binding, operation, member, arguments),
        "SVGGeometryElement" => DispatchSVGGeometryElement(binding, operation, member, arguments),
        "SVGAElement" => DispatchSVGAElement(binding, operation, member, arguments),
        "SVGSVGElement" => DispatchSVGSVGElement(binding, operation, member, arguments),
        "SVGRectElement" => DispatchSVGRectElement(binding, operation, member, arguments),
        "SVGCircleElement" => DispatchSVGCircleElement(binding, operation, member, arguments),
        "SVGEllipseElement" => DispatchSVGEllipseElement(binding, operation, member, arguments),
        "SVGLineElement" => DispatchSVGLineElement(binding, operation, member, arguments),
        "SVGImageElement" => DispatchSVGImageElement(binding, operation, member, arguments),
        "SVGUseElement" => DispatchSVGUseElement(binding, operation, member, arguments),
        "SVGForeignObjectElement" => {
            DispatchSVGForeignObjectElement(binding, operation, member, arguments)
        }
        "SVGGradientElement" => DispatchSVGGradientElement(binding, operation, member, arguments),
        "SVGFilterElement" => DispatchSVGFilterElement(binding, operation, member, arguments),
        "SVGFEImageElement" => DispatchSVGFEImageElement(binding, operation, member, arguments),
        "SVGTextPathElement" => DispatchSVGTextPathElement(binding, operation, member, arguments),
        "SVGMPathElement" => DispatchSVGMPathElement(binding, operation, member, arguments),
        "SVGScriptElement" => DispatchSVGScriptElement(binding, operation, member, arguments),
        "SVGPatternElement" => DispatchSVGPatternElement(binding, operation, member, arguments),
        "SVGSymbolElement" => DispatchSVGSymbolElement(binding, operation, member, arguments),
        "SVGMarkerElement" => DispatchSVGMarkerElement(binding, operation, member, arguments),
        "SVGViewElement" => DispatchSVGViewElement(binding, operation, member, arguments),
        _ => None,
    }
}
