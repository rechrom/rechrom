#![allow(non_snake_case)]

// Painter family: box. Names only its own family's modules, the
// painter base, paint_artifact, prepaint, layout and value roots; other
// families are reached through the PainterRegistry.

use std::cell::RefCell;

use foundation::EBoxDecorationBreak;
use layout::values::Display;
use paint_input_types::layout_input::{Offset, PaintImage, Size, TransformMatrix};
use paint_input_types::paint_input::{NinePieceImagePaint, PaintImageTileRule, PaintShader};

use crate::paint_object::FragmentPaintOffset;
use crate::geometry_mapper::{MultiplyTransforms, TranslationTransform};
use crate::nine_piece_image_grid::{NinePiece, NinePieceDrawInfo, NinePieceImageGrid};
use crate::paint_context::PaintContext;
use crate::paint_engine::{
    DisplayItem, DisplayItemType, PaintPhase, ResolveDocumentImageContainerKey,
};
use crate::paint_shader_resolver::ResolvePaintShader;
use crate::paint_object::PaintObject;
use crate::fragment_style::FragmentStyle;
use crate::PaintRect;

// cpp: paint/nine_piece_image_painter.cc:38-43
struct TileParameters {
    scale_factor: f64,
    phase: f64,
    spacing: f64,
}

impl Default for TileParameters {
    fn default() -> Self {
        Self {
            scale_factor: 1.0,
            phase: 0.0,
            spacing: 0.0,
        }
    }
}

// cpp: paint/nine_piece_image_painter.cc:23-73
fn ComputeTileParameters(
    rule: PaintImageTileRule,
    destination: f64,
    source: f64,
) -> Option<TileParameters> {
    if !destination.is_finite() || !source.is_finite() || destination <= 0.0 || source <= 0.0 {
        panic!("nine-piece tile extent is invalid");
    }
    match rule {
        PaintImageTileRule::kRound => {
            let repetitions = (destination / source).round().max(1.0);
            Some(TileParameters {
                scale_factor: destination / (source * repetitions),
                phase: 0.0,
                spacing: 0.0,
            })
        }
        PaintImageTileRule::kRepeat => Some(TileParameters {
            scale_factor: 1.0,
            phase: (destination - source) / 2.0,
            spacing: 0.0,
        }),
        PaintImageTileRule::kSpace => {
            let repetitions = (destination / source).floor();
            if repetitions < 1.0 {
                return None;
            }
            let spacing = (destination - source * repetitions) / (repetitions + 1.0);
            Some(TileParameters {
                scale_factor: 1.0,
                phase: spacing,
                spacing,
            })
        }
        PaintImageTileRule::kStretch => Some(TileParameters::default()),
    }
}

// Resource lookup is the typed equivalent of StyleImage::GetImage at
// nine_piece_image_painter.cc:214-227.
fn FindImage<'a>(node: PaintObject<'a, '_>, id: u64) -> Option<&'a PaintImage> {
    let Some(resources) = node.DocumentResources() else {
        return None;
    };
    let found = resources.images.iter().find(|image| image.id == id)?;
    if found.width == 0
        || found.height == 0
        || !found.resolution_scale.is_finite()
        || found.resolution_scale <= 0.0
        || found
            .BitmapPixels()
            .is_some_and(|pixels| pixels.len() != found.width as usize * found.height as usize * 4)
    {
        panic!("border image resource is invalid");
    }
    Some(found)
}

// Paint's retained local cull is applied before emitting backend-neutral ops.
fn Intersects(a: &PaintRect, b: &PaintRect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

fn IsVisible(node: PaintObject<'_, '_>, rect: &PaintRect) -> bool {
    let Some(cull_rect) = node.cull_rect() else {
        return true;
    };
    Intersects(rect, &cull_rect)
}

// cpp: paint/nine_piece_image_painter.cc:75-85
fn ShouldTile(info: &NinePieceDrawInfo) -> bool {
    !info.is_corner_piece
        && (info.horizontal_rule != PaintImageTileRule::kStretch
            || info.vertical_rule != PaintImageTileRule::kStretch)
}

fn ScaleTransform(x: f64, y: f64) -> TransformMatrix {
    let mut output = TransformMatrix::default();
    output.values[0] = x;
    output.values[5] = y;
    output
}

/// Paint one source-image subrect through the same affine crop mapping used
/// by DrawImageRect. Keeping the resolved gradient in source coordinates is
/// important: each border-image piece is a crop of one generated image, not a
/// newly resolved gradient whose geometry follows the destination piece.
fn AppendGradientPiece(
    node: PaintObject<'_, '_>,
    context: &RefCell<PaintContext<'_>>,
    phase: PaintPhase,
    source: PaintRect,
    destination: PaintRect,
    shader: &PaintShader,
) {
    if source.width <= 0.0
        || source.height <= 0.0
        || destination.width <= 0.0
        || destination.height <= 0.0
    {
        return;
    }
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    let scale = ScaleTransform(
        destination.width / source.width,
        destination.height / source.height,
    );
    let transform = MultiplyTransforms(
        &TranslationTransform(destination.x, destination.y),
        &MultiplyTransforms(&scale, &TranslationTransform(-source.x, -source.y)),
    );
    let mut output = context.borrow_mut();
    output.Append(
        DisplayItem {
            r#type: DisplayItemType::kSave,
            phase,
            node_id: fragment.ViewNodeId(),
            ..Default::default()
        },
        node,
    );
    output.Append(
        DisplayItem {
            r#type: DisplayItemType::kConcat,
            phase,
            node_id: fragment.ViewNodeId(),
            transform,
            ..Default::default()
        },
        node,
    );
    output.Append(
        DisplayItem {
            r#type: DisplayItemType::kDrawGradientRect,
            phase,
            node_id: fragment.ViewNodeId(),
            rect: source,
            tile_rect: source,
            paint_shader: Some(shader.clone()),
            ..Default::default()
        },
        node,
    );
    output.Append(
        DisplayItem {
            r#type: DisplayItemType::kRestore,
            phase,
            node_id: fragment.ViewNodeId(),
            ..Default::default()
        },
        node,
    );
}

fn AppendGradientTiledPiece(
    node: PaintObject<'_, '_>,
    context: &RefCell<PaintContext<'_>>,
    phase: PaintPhase,
    info: &NinePieceDrawInfo,
    shader: &PaintShader,
) {
    let horizontal = ComputeTileParameters(
        info.horizontal_rule,
        info.destination.width,
        info.source.width * info.tile_scale.x,
    );
    let vertical = ComputeTileParameters(
        info.vertical_rule,
        info.destination.height,
        info.source.height * info.tile_scale.y,
    );
    let (Some(horizontal), Some(vertical)) = (horizontal, vertical) else {
        return;
    };
    let tile_width = info.source.width * info.tile_scale.x * horizontal.scale_factor;
    let tile_height = info.source.height * info.tile_scale.y * vertical.scale_factor;
    let step_x = tile_width + horizontal.spacing;
    let step_y = tile_height + vertical.spacing;
    if tile_width <= 0.0 || tile_height <= 0.0 || step_x <= 0.0 || step_y <= 0.0 {
        return;
    }
    let nominal_x = info.destination.x + horizontal.phase;
    let nominal_y = info.destination.y + vertical.phase;
    let first_x = if info.horizontal_rule != PaintImageTileRule::kStretch {
        nominal_x - ((nominal_x - info.destination.x) / step_x).ceil() * step_x
    } else {
        nominal_x
    };
    let first_y = if info.vertical_rule != PaintImageTileRule::kStretch {
        nominal_y - ((nominal_y - info.destination.y) / step_y).ceil() * step_y
    } else {
        nominal_y
    };
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    context.borrow_mut().Append(
        DisplayItem {
            r#type: DisplayItemType::kSave,
            phase,
            node_id: fragment.ViewNodeId(),
            ..Default::default()
        },
        node,
    );
    context.borrow_mut().Append(
        DisplayItem {
            r#type: DisplayItemType::kClipRect,
            phase,
            node_id: fragment.ViewNodeId(),
            rect: info.destination,
            antialias: false,
            ..Default::default()
        },
        node,
    );
    let mut y = first_y;
    let mut tile_count = 0_usize;
    while y < info.destination.y + info.destination.height && tile_count < 10_000 {
        let mut x = first_x;
        while x < info.destination.x + info.destination.width && tile_count < 10_000 {
            AppendGradientPiece(
                node,
                context,
                phase,
                info.source,
                PaintRect {
                    x,
                    y,
                    width: tile_width,
                    height: tile_height,
                },
                shader,
            );
            tile_count += 1;
            x += if info.horizontal_rule != PaintImageTileRule::kStretch {
                step_x
            } else {
                info.destination.width + step_x
            };
        }
        y += if info.vertical_rule != PaintImageTileRule::kStretch {
            step_y
        } else {
            info.destination.height + step_y
        };
    }
    context.borrow_mut().Append(
        DisplayItem {
            r#type: DisplayItemType::kRestore,
            phase,
            node_id: fragment.ViewNodeId(),
            ..Default::default()
        },
        node,
    );
}

// cpp: paint/nine_piece_image_painter.h:20-33
pub struct NinePieceImagePainter;

impl NinePieceImagePainter {
    pub fn ReferenceRect(node: PaintObject<'_, '_>) -> PaintRect {
        let fragment = node
            .Fragment()
            .expect("paint tree node has a fragment");
        let mut decoration_area = PaintRect {
            x: FragmentPaintOffset(node).x,
            y: FragmentPaintOffset(node).y,
            width: fragment.ViewSize().width,
            height: fragment.ViewSize().height,
        };
        if fragment.paint.Display() == Display::kInline
            && FragmentStyle(fragment).BoxDecorationBreak() == EBoxDecorationBreak::kSlice
            && fragment.ViewStitchedDecoration().is_some()
        {
            let stitched = fragment.ViewStitchedDecoration().unwrap();
            decoration_area = PaintRect {
                x: FragmentPaintOffset(node).x + stitched.fragment_origin.x - stitched.fragment_offset.x,
                y: FragmentPaintOffset(node).y + stitched.fragment_origin.y - stitched.fragment_offset.y,
                width: stitched.size.width,
                height: stitched.size.height,
            };
        }
        decoration_area
    }

    pub fn Bounds(node: PaintObject<'_, '_>, image: &NinePieceImagePaint) -> PaintRect {
        Self::BoundsWithin(Self::ReferenceRect(node), image)
    }

    pub fn BoundsWithin(reference_rect: PaintRect, image: &NinePieceImagePaint) -> PaintRect {
        PaintRect {
            x: reference_rect.x - image.outsets.left,
            y: reference_rect.y - image.outsets.top,
            width: reference_rect.width + image.outsets.left + image.outsets.right,
            height: reference_rect.height + image.outsets.top + image.outsets.bottom,
        }
    }

    // cpp: paint/nine_piece_image_painter.h:23-30
    // cpp: paint/nine_piece_image_painter.cc:180-244
    pub fn Paint(
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
        phase: PaintPhase,
    ) -> bool {
        let Some(border_image) = node
            .Fragment()
            .expect("paint tree node has a fragment")
            .BorderImage(node.DocumentResources().map(|resources| &**resources))
        else {
            return false;
        };
        Self::PaintImage(node, context, phase, &border_image, None)
    }

    pub fn PaintMaskBox(
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
        phase: PaintPhase,
    ) -> bool {
        let Some(mask_box_image) = node
            .Fragment()
            .expect("paint tree node has a fragment")
            .MaskBoxImage(node.DocumentResources().map(|resources| &**resources))
        else {
            return false;
        };
        Self::PaintImage(node, context, phase, &mask_box_image, None)
    }

    pub fn PaintMaskBoxWithin(
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
        phase: PaintPhase,
        reference_rect: PaintRect,
    ) -> bool {
        let Some(mask_box_image) = node
            .Fragment()
            .expect("paint tree node has a fragment")
            .MaskBoxImage(node.DocumentResources().map(|resources| &**resources))
        else {
            return false;
        };
        Self::PaintImage(node, context, phase, &mask_box_image, Some(reference_rect))
    }

    fn PaintImage(
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
        phase: PaintPhase,
        border_image: &NinePieceImagePaint,
        reference_rect: Option<PaintRect>,
    ) -> bool {
        let fragment = node
            .Fragment()
            .expect("paint tree node has a fragment");
        if !border_image.is_loaded {
            return true;
        }
        if !border_image.can_render {
            return false;
        }
        // A loaded StyleImage may still yield no image snapshot. Blink keeps
        // suppressing ordinary borders in that state and records no pieces.
        let image = if border_image.shader.is_none() {
            FindImage(node, border_image.resource_id)
        } else {
            None
        };
        if image.is_none() && border_image.shader.is_none() {
            return true;
        }
        // NinePieceImagePainter::Paint reads the painted fragment's style
        // (nine_piece_image_painter.cc:118-196).
        let style = FragmentStyle(fragment);
        let outsets = &border_image.outsets;
        let sliced_inline_strip = fragment.paint.Display() == Display::kInline
            && style.BoxDecorationBreak() == EBoxDecorationBreak::kSlice
            && fragment.ViewStitchedDecoration().is_some();
        let area = node.PixelSnappedRect(&reference_rect.map_or_else(
            || Self::Bounds(node, border_image),
            |rect| Self::BoundsWithin(rect, border_image),
        ));
        let source_size = border_image.image_size;
        if !source_size.width.is_finite()
            || !source_size.height.is_finite()
            || source_size.width <= 0.0
            || source_size.height <= 0.0
        {
            return true;
        }
        let effective_zoom = f64::from(fragment.paint.EffectiveZoom());
        let image_resolution_scale = border_image.image_resolution_scale;
        if !image_resolution_scale.is_finite() || image_resolution_scale <= 0.0 {
            panic!("border image resolution scale must be finite and positive");
        }
        let document_image_container_key = image.and_then(|image| {
            ResolveDocumentImageContainerKey(
                image,
                Size {
                    width: source_size.width / image_resolution_scale * effective_zoom,
                    height: source_size.height / image_resolution_scale * effective_zoom,
                },
                effective_zoom,
                node.DocumentResources().map(|resources| &**resources),
                (!style.ColorSchemeFlagsIsNormal()).then_some(u8::from(matches!(
                    style.UsedColorScheme(),
                    layout_style::style::color_scheme::mojom::blink::ColorScheme::kDark
                ))),
            )
        });
        let generated_shader = border_image.shader.as_ref().map(|shader| {
            ResolvePaintShader(
                shader,
                node.DocumentResources().map(|resources| &**resources),
                Offset::default(),
                Some(source_size),
            )
        });
        // cpp: core/paint/nine_piece_image_painter.cc:236-239. Keep the
        // DevTools image event at the resolved image/geometry boundary before
        // the nine source pieces are emitted.
        let mut trace = browser_tracing::span("devtools.timeline", "PaintImage");
        trace.set("node_id", fragment.ViewNodeId() as f64);
        trace.set("src_x", 0.0);
        trace.set("src_y", 0.0);
        trace.set("src_width", source_size.width);
        trace.set("src_height", source_size.height);
        trace.set("dest_x", area.x);
        trace.set("dest_y", area.y);
        trace.set("dest_area", area.width * area.height);
        let sides_to_include = if sliced_inline_strip {
            Default::default()
        } else {
            fragment.BorderSides()
        };
        let grid = NinePieceImageGrid::new(
            border_image,
            source_size,
            effective_zoom,
            area,
            sides_to_include,
            node.pixel_snap_scale(),
        );
        if sliced_inline_strip {
            let sides = &fragment.BorderSides();
            let clip = PaintRect {
                x: FragmentPaintOffset(node).x - if sides.left { outsets.left } else { 0.0 },
                y: FragmentPaintOffset(node).y - if sides.top { outsets.top } else { 0.0 },
                width: fragment.ViewSize().width
                    + if sides.left { outsets.left } else { 0.0 }
                    + if sides.right { outsets.right } else { 0.0 },
                height: fragment.ViewSize().height
                    + if sides.top { outsets.top } else { 0.0 }
                    + if sides.bottom { outsets.bottom } else { 0.0 },
            };
            context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kSave,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                node,
            );
            context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kClipRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect: clip,
                    ..Default::default()
                },
                node,
            );
        }
        // The fixed array preserves the C++ uint8_t enum order from kTopLeft through kMiddle.
        const PIECES: [NinePiece; 9] = [
            NinePiece::kTopLeft,
            NinePiece::kBottomLeft,
            NinePiece::kLeft,
            NinePiece::kTopRight,
            NinePiece::kBottomRight,
            NinePiece::kRight,
            NinePiece::kTop,
            NinePiece::kBottom,
            NinePiece::kMiddle,
        ];
        for piece in PIECES {
            let info = grid.GetDrawInfo(piece);
            if !info.is_drawable || !IsVisible(node, &info.destination) {
                continue;
            }
            if let Some(shader) = generated_shader.as_ref() {
                if ShouldTile(&info) {
                    AppendGradientTiledPiece(node, context, phase, &info, shader);
                } else {
                    AppendGradientPiece(
                        node,
                        context,
                        phase,
                        info.source,
                        info.destination,
                        shader,
                    );
                }
                continue;
            }
            let image = image.expect("border image has neither bitmap nor generated shader");
            if !ShouldTile(&info) {
                context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kDrawImageRect,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        rect: info.destination,
                        source_rect: info.source,
                        resource_id: image.id,
                        image_interpolation_quality: style.GetInterpolationQuality(),
                        dynamic_range_limit: *style.GetDynamicRangeLimit(),
                        image_orientation: border_image.image_orientation,
                        document_image_container_key: document_image_container_key.clone(),
                        tile_rule_x: info.horizontal_rule,
                        tile_rule_y: info.vertical_rule,
                        ..Default::default()
                    },
                    node,
                );
                continue;
            }
            let horizontal = ComputeTileParameters(
                info.horizontal_rule,
                info.destination.width,
                info.source.width * info.tile_scale.x,
            );
            let vertical = ComputeTileParameters(
                info.vertical_rule,
                info.destination.height,
                info.source.height * info.tile_scale.y,
            );
            let (Some(horizontal), Some(vertical)) = (horizontal, vertical) else {
                continue;
            };
            let scale = Offset {
                x: info.tile_scale.x * horizontal.scale_factor,
                y: info.tile_scale.y * vertical.scale_factor,
            };
            let phase_offset = Offset {
                x: info.destination.x + horizontal.phase - info.source.x * scale.x,
                y: info.destination.y + vertical.phase - info.source.y * scale.y,
            };
            context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawTiledImage,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect: info.destination,
                    source_rect: info.source,
                    resource_id: image.id,
                    image_interpolation_quality: style.GetInterpolationQuality(),
                    dynamic_range_limit: *style.GetDynamicRangeLimit(),
                    image_orientation: border_image.image_orientation,
                    document_image_container_key: document_image_container_key.clone(),
                    repeat_x: info.horizontal_rule != PaintImageTileRule::kStretch,
                    repeat_y: info.vertical_rule != PaintImageTileRule::kStretch,
                    tile_rule_x: info.horizontal_rule,
                    tile_rule_y: info.vertical_rule,
                    tile_scale: scale,
                    tile_phase: phase_offset,
                    tile_spacing: Size {
                        width: horizontal.spacing,
                        height: vertical.spacing,
                    },
                    ..Default::default()
                },
                node,
            );
        }
        if sliced_inline_strip {
            context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kRestore,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                node,
            );
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use paint_input_types::layout_input::Edges;
    use paint_input_types::paint_input::NinePieceImagePaint;

    use super::{NinePieceImagePainter, PaintRect};

    #[test]
    fn explicit_mask_reference_rect_controls_nine_piece_bounds() {
        let image = NinePieceImagePaint {
            outsets: Edges {
                top: 2.0,
                right: 3.0,
                bottom: 4.0,
                left: 5.0,
            },
            ..NinePieceImagePaint::default()
        };

        assert_eq!(
            NinePieceImagePainter::BoundsWithin(
                PaintRect {
                    x: 16.0,
                    y: 27.0,
                    width: 90.0,
                    height: 70.0,
                },
                &image,
            ),
            PaintRect {
                x: 11.0,
                y: 25.0,
                width: 98.0,
                height: 76.0,
            }
        );
    }
}
