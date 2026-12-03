#![allow(non_snake_case)]

//! The box decoration geometry every painter family reads.
//!
//! Source: third_party/blink/renderer/core/paint/box_painter_base.cc and the
//! file-local helpers of box_fragment_painter.cc that Blink's
//! TablePainter, FieldsetPainter, InlineBoxFragmentPainter,
//! TextDecorationPainter, MathMLPainter, HTMLCanvasPainter and
//! ScrollableAreaPainter reach directly inside the one core/paint target.
//! Rechrom's painter families are separate packages, so the helpers they
//! share live here, unchanged; the BoxFragmentPainter family names them
//! from here too. The one helper that dispatches to another family
//! (DecorationRect: the table and fieldset decoration rects) calls it
//! through the borrowed [`PainterRegistry`].

#[allow(unused_imports)]

use layout::values::PaintStyle;
use layout::result::FragmentPaintData;
use paint_artifact::PaintRect;
use paint_input_types::layout_input::{Edges, Offset, Size};
use paint_input_types::layout_input_types::Color;
use paint_input_types::paint_input::{BackgroundBox, BackgroundImageLayer, PaintCornerRadii};
use prepaint::contoured_border_geometry::{IncludedBorderEdges, ResolveCornerRadiiForStyle};
use prepaint::fragment_data::PrePaintFragmentData;

use crate::paint_auto_dark_mode::{ElementRole, InvertColorIfNeeded, InvertColorIfNeededForStyle};
use layout_style::style::computed_style::ComputedStyle;
use crate::paint_object::PaintObject;
use crate::painter_registry::PainterRegistry;

/// FragmentData::PaintOffset() (fragment_data.h:32-38) in the flat replay
/// space the box painter records every op, DrawingRecorder visual rect and
/// hit-test rect in (PaintObject::FlatPaintOffsetOf): the LOCAL,
/// LayoutUnit-rounded FragmentData offset moved back by the node's
/// flat-to-property delta. Fixture nodes without FragmentData use their own
/// flat offset.
pub fn FragmentPaintOffset(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
) -> Offset {
    node.FlatPaintOffsetOf(fragment_data)
}

/// ToEnclosingRect of a flat rect built from FragmentPaintOffset (the
/// DrawingRecorder visual-rect conversion), enclosed in property space.
pub fn FragmentEnclosingRect(
    node: PaintObject<'_, '_>,
    _fragment_data: Option<&PrePaintFragmentData>,
    rect: PaintRect,
) -> PaintRect {
    node.EnclosingRect(rect)
}

/// The cull rect painters test for `node`. FragmentData carries one only for
/// an object with a PaintLayer (CullRectUpdater::SetFragmentCullRects,
/// cull_rect_updater.cc); every other object keeps its PaintInfo cull rect,
/// which PaintObject::self_cull_rect still carries.
pub fn FragmentSelfCullRect(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
) -> Option<PaintRect> {
    if node.is_paint_layer() {
        if let Some(data) = fragment_data {
            if node
                .SourceCursor()
                .is_some_and(|cursor| cursor.OwnPaintLayer().is_some())
            {
                return data.GetCullRect().Rect();
            }
        }
    }
    node.self_cull_rect()
}

pub fn ShouldForceWhiteBackgroundForPrintEconomyWithStyle(
    fragment: &FragmentPaintData,
    style: &PaintStyle,
) -> bool {
    fragment.paint.IsPrinting()
        && style.print_color_adjust_economy()
        && !fragment.paint.ShouldPrintBackgrounds()
}

/// BoxPainterBase::FillLayerInfo rewrites every authored image to no image in
/// print-economy mode. Only the bottom FillLayer may paint the replacement
/// white color, so a non-bottom image over an otherwise transparent bottom
/// layer must leave the page transparent.
pub fn BackgroundForPainting(
    fragment: &FragmentPaintData,
    style: &PaintStyle,
    background_images: &[BackgroundImageLayer],
) -> (Color, bool) {
    let color = style.background_color();
    let (color, paints_background_images) =
        if ShouldForceWhiteBackgroundForPrintEconomyWithStyle(fragment, style) {
            // BoxBackgroundPaintContext::ShouldSkipBackgroundIfWhite: page
            // border boxes deliberately stay transparent so the paper/PDF
            // viewer white can still be customized by the embedding surface.
            if fragment.IsPageBorderBox() {
                return (Color::default(), false);
            }
            let paints_white = color.alpha > 0.0
                || background_images
                    .iter()
                    .any(|layer| layer.paints_background_color);
            (
                if paints_white {
                    Color {
                        red: 1.0,
                        green: 1.0,
                        blue: 1.0,
                        alpha: 1.0,
                    }
                } else {
                    Color::default()
                },
                false,
            )
        } else if fragment.paint.InForcedColorsMode()
            && fragment.ViewIsInlineBox()
            && style.forced_color_adjust_auto()
        {
            (color, false)
        } else {
            (color, true)
        };
    (
        InvertColorIfNeeded(style, color, ElementRole::kBackground),
        paints_background_images,
    )
}

/// ShouldForceWhiteBackgroundForPrintEconomy over the painted object's live
/// `ComputedStyle` (box_painter_base.cc, BoxPainterBase::
/// ShouldForceWhiteBackgroundForPrintEconomy: `style.PrintColorAdjust() ==
/// EPrintColorAdjust::kEconomy` while printing without backgrounds).
pub fn ShouldForceWhiteBackgroundForPrintEconomyForStyle(
    fragment: &FragmentPaintData,
    style: &ComputedStyle,
) -> bool {
    fragment.paint.IsPrinting()
        && style.PrintColorAdjust() == foundation::EPrintColorAdjust::kEconomy
        && !fragment.paint.ShouldPrintBackgrounds()
}

/// `BackgroundForPainting` over the painted object's live `ComputedStyle`.
/// BoxPainterBase::FillLayerInfo (box_painter_base.cc) forces white only
/// when the bottom FillLayer would paint a color or an image; the
/// background color is the style's resolved `BackgroundColor()`.
/// `auto_dark_mode_paused` is the GraphicsContext's auto-dark state, not a
/// style value.
pub fn BackgroundForPaintingForStyle(
    fragment: &FragmentPaintData,
    style: &ComputedStyle,
    auto_dark_mode_paused: bool,
) -> (Color, bool) {
    let color = layout_style_paint::paint_style_export::StyleColor(style, style.BackgroundColor());
    let (color, paints_background_images) =
        if ShouldForceWhiteBackgroundForPrintEconomyForStyle(fragment, style) {
            // BoxBackgroundPaintContext::ShouldSkipBackgroundIfWhite: page
            // border boxes stay transparent.
            if fragment.IsPageBorderBox() {
                return (Color::default(), false);
            }
            let bottom_layer_has_image = {
                let mut layer = style.BackgroundLayers();
                while let Some(next) = unsafe { layer.Next().as_ref() } {
                    layer = next;
                }
                !layer.GetImage().is_null()
            };
            let paints_white = color.alpha > 0.0 || bottom_layer_has_image;
            (
                if paints_white {
                    Color {
                        red: 1.0,
                        green: 1.0,
                        blue: 1.0,
                        alpha: 1.0,
                    }
                } else {
                    Color::default()
                },
                false,
            )
        } else if fragment.paint.InForcedColorsMode()
            && fragment.ViewIsInlineBox()
            && style.ForcedColorAdjust() == foundation::EForcedColorAdjust::kAuto
        {
            (color, false)
        } else {
            (color, true)
        };
    (
        InvertColorIfNeededForStyle(style, auto_dark_mode_paused, color, ElementRole::kBackground),
        paints_background_images,
    )
}

pub fn DecorationVisualRect(node: PaintObject<'_, '_>) -> PaintRect {
    DecorationVisualRectFor(node, node.FragmentData())
}

/// DecorationVisualRect with the painted object's FragmentData already
/// resolved.
pub fn DecorationVisualRectFor(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
) -> PaintRect {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    // BoxPainter::VisualRect:124-129; inline boxes use their item ink overflow.
    // The item's InkOverflowRect() is read live from the cursor; a detached
    // fixture without one keeps its stored rect.
    let rect = fragment.ViewBoxSelfVisualOverflow().map_or_else(
        || match node.SourceCursor() {
            Some(cursor) => {
                let ink = cursor
                    .InkOverflowRect()
                    .expect("painted box fragment has source visual overflow");
                PaintRect {
                    x: ink.offset.left.ToDouble(),
                    y: ink.offset.top.ToDouble(),
                    width: ink.size.width.ToDouble(),
                    height: ink.size.height.ToDouble(),
                }
            }
            None => FragmentRectToPaintRect(
                fragment
                    .ViewInkOverflow()
                    .expect("painted box fragment has source visual overflow"),
            ),
        },
        FragmentRectToPaintRect,
    );
    // Source: core/paint/box_fragment_painter.cc:3021-3030 and
    // core/paint/box_painter.cc:124-129. Layout owns visual overflow; Paint
    // only applies the fragment paint offset and enclosing-pixel conversion.
    let paint_offset = FragmentPaintOffset(node, fragment_data);
    FragmentEnclosingRect(node, fragment_data, PaintRect {
        x: paint_offset.x + rect.x,
        y: paint_offset.y + rect.y,
        width: rect.width,
        height: rect.height,
    })
}

fn FragmentRectToPaintRect(rect: paint_input_types::FragmentPaintRect) -> PaintRect {
    PaintRect {
        x: rect.offset.x,
        y: rect.offset.y,
        width: rect.size.width,
        height: rect.size.height,
    }
}

fn Intersects(a: &PaintRect, b: &PaintRect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

pub fn IsVisible(node: PaintObject<'_, '_>, rect: &PaintRect) -> bool {
    // Only a PaintLayer object reads FragmentData's cull rect, so resolve the
    // FragmentData only then (FragmentSelfCullRect).
    let fragment_data = if node.is_paint_layer() {
        node.FragmentData()
    } else {
        None
    };
    IsVisibleInCullRect(FragmentSelfCullRect(node, fragment_data), rect)
}

pub fn IsVisibleInCullRect(self_cull_rect: Option<PaintRect>, rect: &PaintRect) -> bool {
    let Some(self_cull_rect) = self_cull_rect else {
        return true;
    };
    Intersects(rect, &self_cull_rect)
}

/// The box's decoration (border-box) rect: the ::first-line decoration rect,
/// else TablePainter's or FieldsetPainter's decoration rect
/// (table_painters.cc:501-511, fieldset_painter.cc:25-71,81-84), reached
/// through the registry because they belong to other painter families.
pub fn DecorationRect(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
    painters: &PainterRegistry,
) -> PaintRect {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    if let Some(rect) = fragment.ViewFirstLineDecorationRect() {
        let paint_offset = FragmentPaintOffset(node, fragment_data);
        return PaintRect {
            x: paint_offset.x + rect.offset.x,
            y: paint_offset.y + rect.offset.y,
            width: rect.size.width,
            height: rect.size.height,
        };
    }
    // `box_fragment.IsTable()` of the painted box (table_painters.cc).
    if node
        .SourceCursor()
        .and_then(|cursor| cursor.BoxFragment())
        .is_some_and(|box_fragment| box_fragment.IsTable())
    {
        return (painters.table_decoration_rect)(node);
    }
    (painters.fieldset_decoration_rect)(node)
}

/// Resolve the geometry-box aliases only where a concrete CSS layout box is
/// available.  The semantic value itself remains intact on PaintStyleData so
/// special text/border-area behavior is not lost at the package boundary.
pub fn UsedBackgroundGeometryBox(box_type: BackgroundBox) -> BackgroundBox {
    match box_type {
        BackgroundBox::kPaddingBox => BackgroundBox::kPaddingBox,
        // For an element with an associated CSS layout box, fill-box computes
        // to content-box while stroke-box/view-box compute to border-box.
        BackgroundBox::kContentBox | BackgroundBox::kFillBox => BackgroundBox::kContentBox,
        BackgroundBox::kBorderBox
        | BackgroundBox::kStrokeBox
        | BackgroundBox::kViewBox
        | BackgroundBox::kNoClip
        | BackgroundBox::kText
        | BackgroundBox::kBorderArea
        | BackgroundBox::kBorderAreaText => BackgroundBox::kBorderBox,
    }
}

pub fn BackgroundInsets(node: PaintObject<'_, '_>, box_type: BackgroundBox) -> Edges {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    let box_type = UsedBackgroundGeometryBox(box_type);
    if box_type == BackgroundBox::kBorderBox {
        return Edges::default();
    }
    let mut inset = IncludedBorderEdges(fragment);
    if box_type == BackgroundBox::kContentBox {
        inset.top += fragment.Padding().top;
        inset.right += fragment.Padding().right;
        inset.bottom += fragment.Padding().bottom;
        inset.left += fragment.Padding().left;
    }
    inset
}

/// Whether the fragment's style can resolve to a non-zero corner radius.
///
/// Chromium resolves corner radii only `if (style.HasBorderRadius())`
/// (contoured_border_geometry.cc:137-141,245-253) and BoxDecorationData's
/// bleed avoidance reads the same ComputedStyle bit
/// (box_decoration_data.cc:29-31), so a box without radii never resolves
/// them. ComputedStyle::HasBorderRadius() tests each corner's width
/// (computed_style.h:1398-1415); a zero-width corner is degenerate and
/// resolves to a square corner (MakeDegenerateCornerSquare), so every
/// resolved radius is zero. It also answers false under border-shape while
/// the radii stay specified, so a border-shape style, like a detached
/// projection without a live source, keeps the resolving path.
pub fn StyleMayHaveCornerRadius(fragment: &FragmentPaintData) -> bool {
    match fragment.Style() {
        Some(computed) => computed.HasBorderShape() || computed.HasBorderRadius(),
        None => true,
    }
}

pub fn BackgroundRadii(
    node: PaintObject<'_, '_>,
    box_type: BackgroundBox,
    painters: &PainterRegistry,
) -> PaintCornerRadii {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    if !StyleMayHaveCornerRadius(fragment) {
        return PaintCornerRadii::default();
    }
    // Only the decoration size is read, which no paint offset changes, so the
    // FragmentData need not be resolved here.
    let decoration = DecorationRect(node, None, painters);
    ResolveCornerRadiiForStyle(
        node.Style(),
        &fragment.BorderSides(),
        Size {
            width: decoration.width,
            height: decoration.height,
        },
        BackgroundInsets(node, box_type),
    )
}

pub fn BackgroundLayerOccludesFollowingLayers(layer: &BackgroundImageLayer) -> bool {
    layer.image_occludes_next_layers
}

pub fn TextPaintOrigin(node: PaintObject<'_, '_>) -> Offset {
    TextPaintOriginFor(node, node.FragmentData())
}

/// TextPaintOrigin with the painted item's FragmentData already resolved.
pub fn TextPaintOriginFor(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
) -> Offset {
    let mut origin = FragmentPaintOffset(node, fragment_data);
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    if let Some(svg) = fragment.ViewSvgText() {
        origin.x += svg.glyph_origin.x;
        origin.y += svg.glyph_origin.y;
    }
    origin.x += fragment.ViewTextItemFacts().4;
    origin
}
