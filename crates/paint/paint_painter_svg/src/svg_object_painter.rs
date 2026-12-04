#![allow(non_snake_case)]

// Painter family: svg. Names only its own family's modules, the
// painter base, paint_artifact, prepaint, layout and value roots; other
// families are reached through the PainterRegistry.

//! The style reads of Blink's SVGObjectPainter and of
//! SVGLayoutSupport::ApplyStrokeStyleToStrokeData, over the painted object's
//! live `ComputedStyle`.
//!
//! Source: core/paint/svg_object_painter.cc (`SVGObjectPainter::PreparePaint`)
//! and core/layout/svg/svg_layout_support.cc
//! (`SVGLayoutSupport::ApplyStrokeStyleToStrokeData`,
//! `SVGLayoutSupport::ResolveSVGDashArray`). Nothing is projected or stored:
//! each call reads the borrowed style, as the painters read
//! `layout_svg_shape_.StyleRef()`.

use foundation::{LineCap, LineJoin, WindRule};
use style_values::{EShapeRendering, EVectorEffect, EVisibility};
use foundation::{Length};
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::computed_style_constants::EPaintOrder;
use layout_style::style::svg_paint::SVGPaint;
use paint_input_types::layout_input_types::Color;
use paint_input_types::paint_input::{SvgPaintComponent, SvgStrokeLineCap, SvgStrokeLineJoin};

/// `Color::toSkColor4f` of a resolved style color: the paint values are
/// normalized extended sRGB.
pub(crate) fn ToPaintColor(value: foundation::Color) -> Color {
    let (red, green, blue) = value.ToSRGB();
    Color {
        red,
        green,
        blue,
        alpha: value.Alpha(),
    }
}

/// The color branch of SVGObjectPainter::PreparePaint (svg_object_painter.cc)
/// for a non-context paint: `style.VisitedDependentColor(GetCSSPropertyFill()
/// / GetCSSPropertyStroke())` with its alpha multiplied by `FillOpacity()` /
/// `StrokeOpacity()`. None when the paint has no color (`none`, or a `url()`
/// without a fallback color); the url branch is the paint-server resource.
pub(crate) fn ResolvePaintColor(style: &ComputedStyle, apply_to_fill: bool) -> Option<Color> {
    let (paint, visited_paint, alpha): (&SVGPaint, &SVGPaint, f32) = if apply_to_fill {
        (style.FillPaint(), style.InternalVisitedFillPaint(), style.FillOpacity())
    } else {
        (style.StrokePaint(), style.InternalVisitedStrokePaint(), style.StrokeOpacity())
    };
    if paint.IsNone() || !paint.HasColor() {
        return None;
    }
    // Fill / Stroke ColorIncludingFallback under VisitedDependentColor.
    let mut color = ToPaintColor(style.VisitedDependentSvgPaint(paint, visited_paint));
    color.alpha *= alpha;
    Some(color)
}

/// Whether `stroke` (or `fill`) names a paint server (`SVGPaint::HasUrl`).
pub(crate) fn HasPaintUrl(style: &ComputedStyle, apply_to_fill: bool) -> bool {
    if apply_to_fill {
        style.FillPaint().HasUrl()
    } else {
        style.StrokePaint().HasUrl()
    }
}

/// `style.Visibility() == EVisibility::kVisible`, the visibility read
/// SVGShapePainter::Paint hands ScopedSVGPaintState::ComputePaintBehavior
/// (svg_shape_painter.cc).
pub(crate) fn IsVisible(style: &ComputedStyle) -> bool {
    style.Visibility() == EVisibility::kVisible
}

/// The pixel part of `ValueForLength(length, viewport_resolver, style)`
/// (svg_layout_support.cc ApplyStrokeStyleToStrokeData). The
/// SVGViewportResolver percentage base is not reachable from Paint yet, so a
/// percentage contributes nothing, as before this read moved onto the style.
fn LengthPixels(length: &Length) -> f64 {
    if length.IsFixed() {
        return length.Pixels() as f64;
    }
    if length.IsCalculated() {
        let calculation = length.GetCalculationValue();
        if !calculation.IsExpression() {
            let pair = calculation.GetPixelsAndPercent();
            if pair.has_explicit_pixels {
                return pair.pixels as f64;
            }
        }
    }
    0.0
}

/// `stroke_data.SetThickness(ValueForLength(style.StrokeWidth(), ...))`.
pub(crate) fn StrokeThickness(style: &ComputedStyle) -> f64 {
    LengthPixels(style.StrokeWidth().length())
}

/// `ValueForLength(style.StrokeDashOffset(), ...)`.
pub(crate) fn StrokeDashOffset(style: &ComputedStyle) -> f64 {
    LengthPixels(style.StrokeDashOffset())
}

/// SVGLayoutSupport::ResolveSVGDashArray(style.StrokeDashArray(), ...).
pub(crate) fn StrokeDashArray(style: &ComputedStyle) -> Vec<f64> {
    let dash_array = style.StrokeDashArray();
    if dash_array.is_null() {
        return Vec::new();
    }
    unsafe { &*dash_array }.iter().map(LengthPixels).collect()
}

/// `stroke_data.SetLineCap(style.CapStyle())`.
pub(crate) fn StrokeLineCap(style: &ComputedStyle) -> SvgStrokeLineCap {
    match style.CapStyle() {
        LineCap::kButtCap => SvgStrokeLineCap::kButt,
        LineCap::kRoundCap => SvgStrokeLineCap::kRound,
        LineCap::kSquareCap => SvgStrokeLineCap::kSquare,
    }
}

/// `stroke_data.SetLineJoin(style.JoinStyle())`.
pub(crate) fn StrokeLineJoin(style: &ComputedStyle) -> SvgStrokeLineJoin {
    match style.JoinStyle() {
        LineJoin::kMiterJoin => SvgStrokeLineJoin::kMiter,
        LineJoin::kRoundJoin => SvgStrokeLineJoin::kRound,
        LineJoin::kBevelJoin => SvgStrokeLineJoin::kBevel,
    }
}

/// `stroke_data.SetMiterLimit(style.StrokeMiterLimit())`.
pub(crate) fn StrokeMiterLimit(style: &ComputedStyle) -> f64 {
    style.StrokeMiterLimit() as f64
}

/// `FillShape(..., style.FillRule())` / `FillShape(..., style.ClipRule())`.
pub(crate) fn IsEvenOdd(rule: WindRule) -> bool {
    rule == WindRule::RULE_EVENODD
}

/// LayoutSVGShape::HasNonScalingStroke: `style.VectorEffect() ==
/// EVectorEffect::kNonScalingStroke`.
pub(crate) fn HasNonScalingStroke(style: &ComputedStyle) -> bool {
    style.VectorEffect() == EVectorEffect::kNonScalingStroke
}

/// SVGShapePainter::PaintShape's `should_anti_alias`: off for
/// `shape-rendering: crispEdges | optimizeSpeed`.
pub(crate) fn ShouldAntiAlias(style: &ComputedStyle) -> bool {
    style.ShapeRendering() != EShapeRendering::kCrispedges
        && style.ShapeRendering() != EShapeRendering::kOptimizespeed
}

/// `PaintOrderArray paint_order(style.PaintOrder())`
/// (core/style/paint_order_array.h).
pub(crate) fn PaintOrder(style: &ComputedStyle) -> [SvgPaintComponent; 3] {
    use SvgPaintComponent::{kFill as F, kMarkers as M, kStroke as S};
    match style.PaintOrder() {
        EPaintOrder::kPaintOrderNormal | EPaintOrder::kPaintOrderFillStrokeMarkers => [F, S, M],
        EPaintOrder::kPaintOrderFillMarkersStroke => [F, M, S],
        EPaintOrder::kPaintOrderStrokeFillMarkers => [S, F, M],
        EPaintOrder::kPaintOrderStrokeMarkersFill => [S, M, F],
        EPaintOrder::kPaintOrderMarkersFillStroke => [M, F, S],
        EPaintOrder::kPaintOrderMarkersStrokeFill => [M, S, F],
    }
}
