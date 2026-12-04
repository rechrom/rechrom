//! Canonical solid-shape geometry of an SVG mask child, as the shape a
//! LayoutSVGResourceMasker child paints, projected from its ComputedStyle.

use paint_input_types::layout_input::Offset;
use paint_input_types::paint_input::{SvgClipGeometry, SvgClipLength};

// SVGLengthConversionData consumes canonical computed lengths. Preserve the
// unresolved linear percentage part until Paint knows the reference viewport;
// source fixed lengths carry effective zoom, while SVG resource units do not.
fn clip_length(value: &foundation::Length, zoom: f32) -> Result<SvgClipLength, String> {
    if value.IsAuto() {
        return Ok(SvgClipLength::default());
    }
    let pair = if value.IsFixed() || value.IsPercent() {
        value.GetPixelsAndPercent()
    } else if value.IsCalculated() && !value.GetCalculationValue().IsExpression() {
        value.GetCalculationValue().GetPixelsAndPercent()
    } else {
        return Err("unsupported computed SVG clip geometry length".into());
    };
    let length = SvgClipLength {
        value: if pair.has_explicit_pixels {
            f64::from(pair.pixels) / f64::from(zoom)
        } else {
            0.0
        },
        percentage: if pair.has_explicit_percent {
            f64::from(pair.percent) / 100.0
        } else {
            0.0
        },
    };
    if !length.value.is_finite() || !length.percentage.is_finite() {
        return Err("non-finite computed SVG clip geometry length".into());
    }
    Ok(length)
}

fn computed_shape_geometry(
    tag: &str,
    style: &layout_style::style::computed_style::ComputedStyle,
) -> Result<Option<SvgClipGeometry>, String> {
    let zoom = style.EffectiveZoom().max(f32::MIN_POSITIVE);
    let length = |value: &foundation::Length| clip_length(value, zoom);
    Ok(match tag {
        "circle" => Some(SvgClipGeometry::kCircle {
            cx: length(style.Cx())?,
            cy: length(style.Cy())?,
            r: length(style.R())?,
        }),
        "ellipse" => Some(SvgClipGeometry::kEllipse {
            cx: length(style.Cx())?,
            cy: length(style.Cy())?,
            rx: length(if style.Rx().IsAuto() {
                style.Ry()
            } else {
                style.Rx()
            })?,
            ry: length(if style.Ry().IsAuto() {
                style.Rx()
            } else {
                style.Ry()
            })?,
        }),
        "rect" => Some(SvgClipGeometry::kRect {
            x: length(style.X())?,
            y: length(style.Y())?,
            width: length(style.Width())?,
            height: length(style.Height())?,
            rx: (!style.Rx().IsAuto())
                .then(|| length(style.Rx()))
                .transpose()?,
            ry: (!style.Ry().IsAuto())
                .then(|| length(style.Ry()))
                .transpose()?,
        }),
        _ => None,
    })
}

/// Canonical solid-shape resource geometry. Percent geometry needs a deferred
/// resource viewport and is explicit unsupported in this recording slice.
pub fn SVGMaskShape(
    document: &crate::Document,
    index: usize,
    source: &layout_style::style::computed_style::ComputedStyle,
) -> Result<Option<paint_input_types::layout_input::SvgShapeData>, String> {
    use paint_input_types::layout_input::{SvgShapeData, SvgShapeGeometry};
    let node = document.Node(index);
    if matches!(node.Name(), "path" | "line" | "polyline" | "polygon") {
        if node.Name() == "path" && !source.D().is_null() {
            return Err("CSS d resource geometry".into());
        }
        // LayoutSVGResourceMasker::CreatePaintRecord paints every attached SVG
        // layout child through SVGObjectPainter.  Reuse the identical geometry
        // projection used to build those layout objects for path-like children,
        // including open polyline contours.  An empty/invalid geometry remains
        // an attached no-op shape rather than turning a supported child kind
        // into an unsupported mask resource.
        return Ok(Some(
            super::svg_shape_data::SVGShapeDataForResourceNode(node)
                .unwrap_or_default(),
        ));
    }
    let fixed = |v: SvgClipLength| {
        if v.percentage == 0.0 {
            Ok(v.value)
        } else {
            Err("percentage mask child geometry".to_owned())
        }
    };
    let mut shape = SvgShapeData::default();
    match computed_shape_geometry(node.Name(), source)? {
        Some(SvgClipGeometry::kRect {
            x,
            y,
            width,
            height,
            rx,
            ry,
        }) => {
            shape.geometry = SvgShapeGeometry::kRectangle;
            shape.bounds_offset = Offset {
                x: fixed(x)?,
                y: fixed(y)?,
            };
            shape.bounds_width = fixed(width)?.max(0.0);
            shape.bounds_height = fixed(height)?.max(0.0);
            shape.rectangle_radius_x = rx
                .or(ry)
                .map(fixed)
                .transpose()?
                .unwrap_or(0.0)
                .max(0.0)
                .min(shape.bounds_width / 2.0);
            shape.rectangle_radius_y = ry
                .or(rx)
                .map(fixed)
                .transpose()?
                .unwrap_or(0.0)
                .max(0.0)
                .min(shape.bounds_height / 2.0);
        }
        Some(SvgClipGeometry::kCircle { cx, cy, r }) => {
            let radius = fixed(r)?.max(0.0);
            shape.geometry = SvgShapeGeometry::kEllipse;
            shape.bounds_offset = Offset {
                x: fixed(cx)? - radius,
                y: fixed(cy)? - radius,
            };
            shape.bounds_width = 2.0 * radius;
            shape.bounds_height = 2.0 * radius;
        }
        Some(SvgClipGeometry::kEllipse { cx, cy, rx, ry }) => {
            let (rx, ry) = (fixed(rx)?.max(0.0), fixed(ry)?.max(0.0));
            shape.geometry = SvgShapeGeometry::kEllipse;
            shape.bounds_offset = Offset {
                x: fixed(cx)? - rx,
                y: fixed(cy)? - ry,
            };
            shape.bounds_width = 2.0 * rx;
            shape.bounds_height = 2.0 * ry;
        }
        _ => return Ok(None),
    }
    Ok(Some(shape))
}
