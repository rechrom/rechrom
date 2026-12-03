//! The SVG basic-shape and path geometry LayoutTreeBuilder projects for an
//! SVG graphics element (dom_to_layout/layout_object_tree_builder.cc:195-224,
//! 237-243, 444-474) and the C-locale attribute number parsing it uses.
//! Resource subtrees (<pattern>, <mask>) read the same projection from Style
//! and the SVG resource graphs, so it lives with the node tree below Layout;
//! `dom::layout_mapping` uses it when it attaches the element.

#![allow(non_snake_case)]

use crate::persistent_document::DOMNode;
use crate::svg_path_parser::ParseSVGPathDefault;
use paint_input_types::layout_input::{
    Offset, PaintPathCommand, PaintPathVerb, SvgShapeData, SvgShapeGeometry,
};

unsafe extern "C" {
    fn strtod(begin: *const std::ffi::c_char, end: *mut *mut std::ffi::c_char) -> f64;
}

// Element::getAttribute on the live node (LayoutTreeBuilder reads the
// Element it attaches; there is no projected copy).
pub fn attribute<'a>(element: &'a DOMNode, name: &str) -> Option<&'a str> {
    element.FindAttribute(name).map(|a| a.value.as_str())
}

pub fn c_string_bytes(input: &str) -> Vec<u8> {
    let mut bytes = input.as_bytes().to_vec();
    bytes.push(0);
    bytes
}

pub fn parse_c_double_prefix(input: &str) -> Option<(f64, usize)> {
    let bytes = c_string_bytes(input);
    let begin = bytes.as_ptr().cast::<std::ffi::c_char>();
    let mut end = std::ptr::null_mut();
    let value = unsafe { strtod(begin, &mut end) };
    let consumed = unsafe { end.offset_from(begin) } as usize;
    (consumed != 0).then_some((value, consumed))
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:33-41
pub fn attribute_number(element: &DOMNode, name: &str, fallback: f64) -> f64 {
    let Some(value) = attribute(element, name) else {
        return fallback;
    };
    parse_c_double_prefix(value).map_or(fallback, |(number, _)| number)
}

pub fn cpp_min(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

pub fn cpp_max(a: f64, b: f64) -> f64 {
    if a < b {
        b
    } else {
        a
    }
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:195-224
fn linear_svg_shape(mut points: Vec<Offset>, close: bool) -> Option<SvgShapeData> {
    if points.is_empty() {
        return None;
    }
    if close && points.len() > 1 && points.last() == points.first() {
        points.pop();
    }
    let mut shape = SvgShapeData {
        geometry: SvgShapeGeometry::kPath,
        ..SvgShapeData::default()
    };
    shape.path.reserve(points.len() + usize::from(close));
    shape.path.push(PaintPathCommand {
        verb: PaintPathVerb::kMoveTo,
        point: points[0],
        ..PaintPathCommand::default()
    });
    for point in points.iter().skip(1) {
        shape.path.push(PaintPathCommand {
            verb: PaintPathVerb::kLineTo,
            point: *point,
            ..PaintPathCommand::default()
        });
    }
    if close {
        shape.path.push(PaintPathCommand {
            verb: PaintPathVerb::kClose,
            ..PaintPathCommand::default()
        });
    }
    let mut left = points[0].x;
    let mut right = points[0].x;
    let mut top = points[0].y;
    let mut bottom = points[0].y;
    for point in points {
        left = if point.x < left { point.x } else { left };
        right = if right < point.x { point.x } else { right };
        top = if point.y < top { point.y } else { top };
        bottom = if bottom < point.y { point.y } else { bottom };
    }
    shape.bounds_offset = Offset { x: left, y: top };
    shape.bounds_width = right - left;
    shape.bounds_height = bottom - top;
    Some(shape)
}

/// The shape branch of LayoutTreeBuilder's SVG element metadata: writes the
/// element's geometry into `svg_shape` where element_metadata_svg did,
/// leaving it untouched for a non-shape element or an unparsable path or
/// points list.
pub fn UpdateSVGShapeData(node: &DOMNode, svg_shape: &mut Option<SvgShapeData>) {
    // cpp: dom_to_layout/layout_object_tree_builder.cc:444-474
    if node.Name() == "rect" {
        let x = attribute_number(node, "x", 0.0);
        let y = attribute_number(node, "y", 0.0);
        let rx_attribute = attribute(node, "rx");
        let ry_attribute = attribute(node, "ry");
        let mut rx = cpp_max(0.0, attribute_number(node, "rx", 0.0));
        let mut ry = cpp_max(0.0, attribute_number(node, "ry", 0.0));
        if rx_attribute.is_none() {
            rx = ry;
        }
        if ry_attribute.is_none() {
            ry = rx;
        }
        let width = cpp_max(0.0, attribute_number(node, "width", 0.0));
        let height = cpp_max(0.0, attribute_number(node, "height", 0.0));
        *svg_shape = Some(SvgShapeData {
            geometry: SvgShapeGeometry::kRectangle,
            bounds_offset: Offset { x, y },
            bounds_width: width,
            bounds_height: height,
            rectangle_radius_x: cpp_min(rx, width / 2.0),
            rectangle_radius_y: cpp_min(ry, height / 2.0),
            ..SvgShapeData::default()
        });
    } else if node.Name() == "circle" || node.Name() == "ellipse" {
        let rx = cpp_max(
            0.0,
            attribute_number(
                node,
                if node.Name() == "circle" {
                    "r"
                } else {
                    "rx"
                },
                0.0,
            ),
        );
        let ry = if node.Name() == "circle" {
            rx
        } else {
            cpp_max(0.0, attribute_number(node, "ry", 0.0))
        };
        let cx = attribute_number(node, "cx", 0.0);
        let cy = attribute_number(node, "cy", 0.0);
        *svg_shape = Some(SvgShapeData {
            geometry: SvgShapeGeometry::kEllipse,
            bounds_offset: Offset {
                x: cx - rx,
                y: cy - ry,
            },
            bounds_width: rx * 2.0,
            bounds_height: ry * 2.0,
            ..SvgShapeData::default()
        });
    } else if node.Name() == "line" {
        // cpp: dom_to_layout/layout_object_tree_builder.cc:237-243
        *svg_shape = linear_svg_shape(
            vec![
                Offset {
                    x: attribute_number(node, "x1", 0.0),
                    y: attribute_number(node, "y1", 0.0),
                },
                Offset {
                    x: attribute_number(node, "x2", 0.0),
                    y: attribute_number(node, "y2", 0.0),
                },
            ],
            false,
        );
    } else if node.Name() == "polyline" || node.Name() == "polygon" {
        if let Some(points) = attribute(node, "points") {
            let path = format!("M {points}");
            if let Some(parsed) = ParseSVGPathDefault(&path) {
                *svg_shape =
                    linear_svg_shape(parsed.flattened_points, node.Name() == "polygon");
            }
        }
    } else if node.Name() == "path" {
        if let Some(path) = attribute(node, "d") {
            if let Some(parsed) = ParseSVGPathDefault(path) {
                *svg_shape = Some(SvgShapeData {
                    geometry: SvgShapeGeometry::kPath,
                    bounds_offset: parsed.bounds_offset,
                    bounds_width: parsed.bounds_width,
                    bounds_height: parsed.bounds_height,
                    path: parsed.commands,
                    ..SvgShapeData::default()
                });
            }
        }
    }
}

/// Returns the same geometry projection used when this SVG element enters the
/// LayoutObject tree. Resource subtrees such as <pattern> do not themselves
/// create ordinary layout descendants, but their graphics children must use
/// identical path parsing and shape bounds.
pub fn SVGShapeDataForResourceNode(node: &DOMNode) -> Option<SvgShapeData> {
    let mut svg_shape = None;
    UpdateSVGShapeData(node, &mut svg_shape);
    svg_shape
}
