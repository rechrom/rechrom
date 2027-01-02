// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/svg/ (SVGSVGElement::
// CurrentViewBox / CurrentPreserveAspectRatio / ViewBoxToViewTransform /
// CurrentTranslate / IntrinsicWidth / IntrinsicHeight, SVGFitToViewBox,
// SVGPreserveAspectRatio::Parse, SVGViewportContainerElement's x/y/width/
// height SVGLengths, SVGMarkerElement::orientType / orientAngle,
// SVGGeometryElement::pathLength, SVGTextPathElement, SVGTextContentElement::
// textLength / lengthAdjust, SVGTextPositioningElement x/y/dx/dy/rotate,
// SVGFEImageElement::TargetElement, SVGElement::IsOutermostSVGSVGElement).
//
//! The SVG element attribute values Layout reads from the live element
//! (`LayoutObject::GetNode()` downcast to the SVG element class), parsed on
//! read from the element's attributes, as the SVG element's animated
//! properties hold them in Blink. This is the same parsing the
//! LayoutTreeBuilder projection (`dom::layout_mapping`) performs; Layout
//! reads it here directly instead of from the projected copy.

#![allow(non_snake_case)]

use crate::layout_mapping::svg_shape_data::{attribute, parse_c_double_prefix};
use crate::persistent_document::{DOMNamespace, DOMNode, DOMNodeType, PersistentDocument};
use crate::svg_path_parser::ParseSVGPathDefault;
use foundation::TransformMatrix;
use paint_input_types::layout_input::{Offset, SvgViewBoxData};

/// SVGMarkerElement::orientType() with orientAngle() folded into the angle
/// variant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SVGMarkerOrientValue {
    Angle(f32),
    Auto,
    AutoStartReverse,
}

/// A nested `<svg>` viewport SVGLength as Layout resolves it: user units,
/// a percentage of the parent viewport, or a form not yet translated.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SVGViewportLengthValue {
    kUserUnits(f64),
    kPercentage(f64),
    kUnsupported,
}

/// SVGTextPathElement's referenced `<path>` flattened for LayoutSVGTextPath
/// (layout_svg_text_path.cc:78-89), its startOffset and side.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SVGTextPathGeometry {
    pub points: Vec<Offset>,
    pub start_offset: f64,
    pub reverse_direction: bool,
}

/// The intrinsic sizing an `<svg>` element supplies LayoutSVGRoot::
/// UnscaledNaturalSizingInfo (svg_layout_objects.cc:79-103).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SVGNaturalSizing {
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub aspect_ratio: Option<f64>,
}

fn LowerASCII(value: &str) -> String {
    value.to_ascii_lowercase()
}

// SVGNumberList::Parse over a whitespace/comma separated list; an invalid
// or non-finite entry discards the list.
pub(crate) fn SVGNumberList(element: &DOMNode, name: &str) -> Vec<f64> {
    let Some(input) = attribute(element, name) else {
        return Vec::new();
    };
    let mut cursor = 0;
    let mut values = Vec::new();
    while cursor < input.len() {
        while cursor < input.len()
            && (input.as_bytes()[cursor].is_ascii_whitespace() || input.as_bytes()[cursor] == b',')
        {
            cursor += 1;
        }
        if cursor == input.len() {
            break;
        }
        let Some((value, consumed)) = parse_c_double_prefix(&input[cursor..]) else {
            return Vec::new();
        };
        if !value.is_finite() {
            return Vec::new();
        }
        values.push(value);
        cursor += consumed;
    }
    values
}

// A finite, non-empty numeric attribute (SVGNumber / SVGLength user units).
pub(crate) fn FiniteAttributeNumber(element: &DOMNode, name: &str) -> Option<f64> {
    let value = attribute(element, name)?;
    if value.is_empty() {
        return None;
    }
    let (number, _) = parse_c_double_prefix(value)?;
    number.is_finite().then_some(number)
}

// SVGElement::IsOutermostSVGSVGElement, core/svg/svg_element.cc:116-139:
// a direct-parent test. An intervening SVG group is still inside the SVG
// coordinate system, whereas foreignObject and non-SVG parents establish an
// HTML/SVG boundary.
fn HasOutermostParent(document: &PersistentDocument, index: usize) -> bool {
    document.Node(index).Parent().is_none_or(|parent| {
        let parent = document.Node(parent);
        parent.Namespace() != DOMNamespace::kSVG || parent.Name() == "foreignObject"
    })
}

/// Whether the `<svg>` element is a nested viewport container rather than
/// an outermost root (an instance element or an SVG-parented svg).
pub(crate) fn IsNestedSVGViewport(document: &PersistentDocument, index: usize) -> bool {
    document.CorrespondingSVGElement(index).is_some() || !HasOutermostParent(document, index)
}

// SVGPreserveAspectRatio::Parse, applied to the parsed viewBox.
fn ParsePreserveAspectRatio(value: &str, view_box: &mut SvgViewBoxData) {
    let parts: Vec<&str> = value.split_ascii_whitespace().collect();
    let mut index = usize::from(parts.first() == Some(&"defer"));
    if index >= parts.len() {
        return;
    }
    let align = parts[index];
    index += 1;
    if align == "none" {
        view_box.preserve_none = true;
    } else {
        let bytes = align.as_bytes();
        if bytes.len() == 8 && bytes[0] == b'x' && bytes[4] == b'Y' {
            let horizontal = &bytes[1..4];
            let vertical = &bytes[5..8];
            if horizontal == b"Min" {
                view_box.align_x = -1;
            } else if horizontal == b"Max" {
                view_box.align_x = 1;
            }
            if vertical == b"Min" {
                view_box.align_y = -1;
            } else if vertical == b"Max" {
                view_box.align_y = 1;
            }
        }
    }
    if index < parts.len() && parts[index] == "slice" {
        view_box.slice = true;
    }
}

/// SVGSVGElement / SVGMarkerElement viewBox (SVGFitToViewBox) with its
/// preserveAspectRatio, the SVGSVGElement intrinsic width/height, and for
/// the outermost `<svg>` the document's SVGViewSpec override
/// (SVGSVGElement::CurrentViewBox / CurrentPreserveAspectRatio /
/// ViewBoxToViewTransform). None for other elements.
pub(crate) fn SVGViewBoxAndNaturalSizing(
    document: &PersistentDocument,
    index: usize,
) -> Option<(Option<SvgViewBoxData>, SVGNaturalSizing)> {
    let node = document.Node(index);
    if foundation::WEB_MODULES.svg.is_none()
        || node.Namespace() != DOMNamespace::kSVG
        || !matches!(node.Name(), "svg" | "marker")
    {
        return None;
    }
    let mut sizing = SVGNaturalSizing::default();
    let mut view_box_data = None;
    // LayoutSVGRoot::UnscaledNaturalSizingInfo reads SVGSVGElement's
    // intrinsic width/height independently from the viewBox: a viewBox
    // supplies only an aspect ratio, absolute width/height attributes supply
    // the natural size.
    // SVGSVGElement::IntrinsicWidth/Height (svg_svg_element.cc:665-691).
    // Resolve absolute SVG lengths through the same parser as a viewport.
    // A percentage contributes no intrinsic dimension. Zero is explicit.
    let intrinsic_length = |name| match SVGViewportLength(attribute(node, name)?) {
        SVGViewportLengthValue::kUserUnits(length) => Some(length.max(0.0)),
        SVGViewportLengthValue::kPercentage(_) | SVGViewportLengthValue::kUnsupported => None,
    };
    sizing.width = intrinsic_length("width");
    sizing.height = intrinsic_length("height");
    let view_box = SVGNumberList(node, "viewBox");
    // SVGFitToViewBox::HasValidViewBox retains zero dimensions: an empty
    // valid viewBox disables painting; it is not equivalent to absence.
    if view_box.len() == 4 && view_box[2] >= 0.0 && view_box[3] >= 0.0 {
        let mut resolved = SvgViewBoxData {
            x: view_box[0],
            y: view_box[1],
            width: view_box[2],
            height: view_box[3],
            ..SvgViewBoxData::default()
        };
        if let Some(aspect_ratio) = attribute(node, "preserveAspectRatio") {
            ParsePreserveAspectRatio(aspect_ratio, &mut resolved);
        }
        view_box_data = Some(resolved);
        if view_box[2] > 0.0 && view_box[3] > 0.0 {
            sizing.aspect_ratio = Some(view_box[2] / view_box[3]);
        }
    }
    if let (Some(width), Some(height)) = (sizing.width, sizing.height) {
        if width > 0.0 && height > 0.0 {
            sizing.aspect_ratio = Some(width / height);
        }
    }
    if node.Name() == "marker" {
        return Some((view_box_data, SVGNaturalSizing::default()));
    }
    // SVGImageViewInfo is document-owned and overrides the root's authored
    // values only for the active recording.
    if let Some(view) = document.SVGImageViewSpecFor(index) {
        if let Some([x, y, width, height]) = view.view_box {
            let has_intrinsic_dimensions = sizing.width.is_some() && sizing.height.is_some();
            let inherited = view_box_data;
            view_box_data = Some(SvgViewBoxData {
                x,
                y,
                width,
                height,
                preserve_none: inherited.is_some_and(|v| v.preserve_none),
                slice: inherited.is_some_and(|v| v.slice),
                align_x: inherited.map_or(0, |v| v.align_x),
                align_y: inherited.map_or(0, |v| v.align_y),
                ..Default::default()
            });
            if sizing.width.is_none() {
                sizing.width = Some(width);
            }
            if sizing.height.is_none() {
                sizing.height = Some(height);
            }
            if !has_intrinsic_dimensions {
                sizing.aspect_ratio = (height > 0.0).then_some(width / height);
            }
        }
        if view_box_data.is_none() && view.transform.is_some() {
            if let (Some(width), Some(height)) = (sizing.width, sizing.height) {
                if width > 0.0 && height > 0.0 {
                    view_box_data = Some(SvgViewBoxData {
                        width,
                        height,
                        preserve_none: true,
                        ..Default::default()
                    });
                }
            }
        }
        if let (Some(view_box), Some(preserve)) =
            (view_box_data.as_mut(), view.preserve_aspect_ratio)
        {
            view_box.preserve_none = preserve.preserve_none;
            view_box.slice = preserve.slice;
            view_box.align_x = preserve.align_x;
            view_box.align_y = preserve.align_y;
        }
        if let (Some(view_box), Some([a, b, c, d, e, f])) = (view_box_data.as_mut(), view.transform)
        {
            let mut matrix = TransformMatrix::default();
            matrix.values[0] = a;
            matrix.values[1] = b;
            matrix.values[4] = c;
            matrix.values[5] = d;
            matrix.values[12] = e;
            matrix.values[13] = f;
            view_box.view_transform = Some(matrix);
        }
    }
    // core/svg/svg_svg_element.cc:619-645 ShouldSynthesizeViewBox /
    // CurrentViewBoxRect: the document element of an SVGImage with no
    // viewBox synthesizes one from its width/height, so an <img> drawing
    // the image into a container of another size scales its content.
    // Relative width/height resolve against the viewport, which makes the
    // synthesized viewBox the viewport itself (an identity mapping), so only
    // absolute dimensions need a synthesized box here.
    if view_box_data.is_none() && document.IsSVGImageRoot(index) {
        if let (Some(width), Some(height)) = (sizing.width, sizing.height) {
            if width > 0.0 && height > 0.0 {
                let mut synthesized = SvgViewBoxData {
                    width,
                    height,
                    ..SvgViewBoxData::default()
                };
                if let Some(aspect_ratio) = attribute(node, "preserveAspectRatio") {
                    ParsePreserveAspectRatio(aspect_ratio, &mut synthesized);
                }
                view_box_data = Some(synthesized);
            }
        }
    }
    // An inner SVG is a viewport container, not a replaced element with
    // intrinsic sizing; its viewBox is retained.
    if IsNestedSVGViewport(document, index) {
        sizing = SVGNaturalSizing::default();
    }
    Some((view_box_data, sizing))
}

// SVGLength::SetValueAsString for SVGViewportContainerElement's x/y/width/
// height. Only numeric user units, percentages and CSS absolute lengths are
// translated; other syntax stays explicitly unsupported rather than losing
// its unit (strtod's permissive prefix would accept hexadecimal numbers).
pub(crate) fn SVGViewportLength(value: &str) -> SVGViewportLengthValue {
    let value = value.trim_matches(|c: char| c.is_ascii_whitespace());
    let bytes = value.as_bytes();
    let mut cursor = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let integer_start = cursor;
    while bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
        cursor += 1;
    }
    let mut has_digits = cursor > integer_start;
    if bytes.get(cursor) == Some(&b'.') && bytes.get(cursor + 1).is_some_and(u8::is_ascii_digit) {
        cursor += 1;
        while bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
            cursor += 1;
        }
        has_digits = true;
    }
    if !has_digits {
        return SVGViewportLengthValue::kUnsupported;
    }
    if matches!(bytes.get(cursor), Some(b'e' | b'E')) {
        let exponent_start = cursor;
        cursor += 1;
        if matches!(bytes.get(cursor), Some(b'+' | b'-')) {
            cursor += 1;
        }
        let digits_start = cursor;
        while bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
            cursor += 1;
        }
        if cursor == digits_start {
            cursor = exponent_start;
        }
    }
    let Ok(number) = value[..cursor].parse::<f64>() else {
        return SVGViewportLengthValue::kUnsupported;
    };
    if !number.is_finite() {
        return SVGViewportLengthValue::kUnsupported;
    }
    let unit = value[cursor..].to_ascii_lowercase();
    if unit == "%" {
        return SVGViewportLengthValue::kPercentage(number);
    }
    let scale = match unit.as_str() {
        "" | "px" => 1.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        "q" => 96.0 / 101.6,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        _ => return SVGViewportLengthValue::kUnsupported,
    };
    let resolved = number * scale;
    if resolved.is_finite() {
        SVGViewportLengthValue::kUserUnits(resolved)
    } else {
        SVGViewportLengthValue::kUnsupported
    }
}

// SVGMarkerElement orient (SVGAnimatedOrientType / SVGAngle::SetValueAsString).
pub(crate) fn SVGMarkerOrient(node: &DOMNode) -> SVGMarkerOrientValue {
    let angle = |value: &str| {
        let value = value.trim_end_matches(|c: char| c.is_ascii_whitespace());
        let (number, multiplier) = if let Some(n) = value.strip_suffix("deg") {
            (n, 1.)
        } else if let Some(n) = value.strip_suffix("grad") {
            (n, 0.9)
        } else if let Some(n) = value.strip_suffix("rad") {
            (n, 180. / std::f32::consts::PI)
        } else if let Some(n) = value.strip_suffix("turn") {
            (n, 360.)
        } else {
            (value, 1.)
        };
        if number.len() != value.len()
            && number
                .as_bytes()
                .last()
                .is_some_and(u8::is_ascii_whitespace)
        {
            return 0.;
        }
        number
            .trim_start_matches(|c: char| c.is_ascii_whitespace())
            .parse::<f32>()
            .ok()
            .filter(|n| n.is_finite())
            .map_or(0., |n| n * multiplier)
    };
    match attribute(node, "orient").unwrap_or("0") {
        "auto" => SVGMarkerOrientValue::Auto,
        "auto-start-reverse" => SVGMarkerOrientValue::AutoStartReverse,
        other => SVGMarkerOrientValue::Angle(angle(other)),
    }
}

// SVGGeometryElement::pathLength: the authored non-negative finite number.
pub(crate) fn SVGPathLength(node: &DOMNode) -> Option<f32> {
    attribute(node, "pathLength")
        .and_then(|s| {
            s.trim_matches(|c: char| c.is_ascii_whitespace())
                .parse::<f32>()
                .ok()
        })
        .filter(|v| v.is_finite() && *v >= 0.)
}

// SVGTextContentElement::lengthAdjust: spacingAndGlyphs, else spacing.
pub(crate) fn SVGLengthAdjustIsSpacingAndGlyphs(node: &DOMNode) -> bool {
    attribute(node, "lengthAdjust").is_some_and(|adjust| LowerASCII(adjust) == "spacingandglyphs")
}

// SVGTextPathElement: the href target `<path>`'s single flattened subpath,
// with startOffset (a percentage of the path length, or user units) and side.
pub(crate) fn SVGTextPathLayoutPath(
    document: &PersistentDocument,
    index: usize,
) -> Option<SVGTextPathGeometry> {
    let node = document.Node(index);
    // SVGTextPathElement::BuildPendingResource (svg_text_path_element.cc):
    // ClearResourceReferences, then AddReferenceTo(target) for a <path>
    // target, so a change at the target notifies this element through
    // SVGElement::NotifyIncomingReferences (svg_element.cc:1040-1100).
    document.ClearSVGReferences(node.Id());
    let href = attribute(node, "href")?;
    let id = href.strip_prefix('#').filter(|id| !id.is_empty())?;
    let path = document.Node(document.FindSVGResourceById(index, id)?);
    if path.Namespace() != DOMNamespace::kSVG || path.Name() != "path" {
        return None;
    }
    document.AddSVGReference(node.Id(), path.Id());
    let parsed = ParseSVGPathDefault(attribute(path, "d")?)?;
    if !parsed.single_subpath || parsed.flattened_points.len() < 2 {
        return None;
    }
    let points = parsed.flattened_points;
    let mut start_offset = 0.0;
    if let Some(start) = attribute(node, "startOffset") {
        if start.ends_with('%') {
            if let Some((percentage, consumed)) = parse_c_double_prefix(start) {
                if start.as_bytes().get(consumed) == Some(&b'%') {
                    let length: f64 = points
                        .windows(2)
                        .map(|p| (p[1].x - p[0].x).hypot(p[1].y - p[0].y))
                        .sum();
                    start_offset = length * percentage / 100.0;
                }
            }
        } else {
            start_offset = parse_c_double_prefix(start).map_or(0.0, |(number, _)| number);
        }
    }
    Some(SVGTextPathGeometry {
        points,
        start_offset,
        reverse_direction: attribute(node, "side").is_some_and(|side| LowerASCII(side) == "right"),
    })
}

// LayoutSVGResourceFilter::FindCycleFromSelf (cc:68-82) visits the direct
// feImage children's SVGFEImageElement::TargetElement, not a flattened
// filter graph.
pub(crate) fn SVGFilterImageTargets(document: &PersistentDocument, index: usize) -> Vec<usize> {
    let node = document.Node(index);
    let mut targets = Vec::new();
    for child in node.Children().iter().copied() {
        let image = document.Node(child);
        if image.Type() != DOMNodeType::kElement || !image.IsElement("feImage", DOMNamespace::kSVG)
        {
            continue;
        }
        let target = attribute(image, "href")
            .or_else(|| attribute(image, "xlink:href"))
            .and_then(|url| url.strip_prefix('#'))
            .filter(|id| !id.contains('%'))
            .and_then(|id| document.FindSVGResourceById(child, id));
        if let Some(target) =
            target.filter(|target| document.Node(*target).Namespace() == DOMNamespace::kSVG)
        {
            targets.push(target);
        }
    }
    targets
}
