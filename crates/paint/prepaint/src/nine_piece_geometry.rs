#![allow(non_snake_case)]

use paint_input_types::layout_input::{Offset, PaintImage, Size};
use paint_input_types::paint_input::{
    NinePieceImagePaint, PaintImageTileRule, PaintReflectionMaskLayer,
};

use crate::nine_piece_image_grid::{NinePiece, NinePieceDrawInfo, NinePieceImageGrid};
use crate::paint_shader_resolver::ResolvePaintShader;
use crate::pre_paint_tree_walk::PaintTreeNode;
use paint_artifact::{PaintRect, ResolveDocumentImageContainerKey};

// cpp: paint/nine_piece_image_painter.cc:14-18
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

// cpp: paint/nine_piece_image_painter.cc:20-48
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

// cpp: paint/nine_piece_image_painter.cc:50-68
fn FindImage<'a>(node: &'a PaintTreeNode<'_>, id: u64) -> Option<&'a PaintImage> {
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

// cpp: paint/nine_piece_image_painter.cc:82-86
fn ShouldTile(info: &NinePieceDrawInfo) -> bool {
    !info.is_corner_piece
        && (info.horizontal_rule != PaintImageTileRule::kStretch
            || info.vertical_rule != PaintImageTileRule::kStretch)
}

// cpp: paint/nine_piece_image_painter.h:7-14
pub struct NinePieceImageGeometry;

impl NinePieceImageGeometry {
    pub fn ReferenceRect(node: &PaintTreeNode<'_>) -> PaintRect {
        let fragment = node
            .fragment
            .as_deref()
            .expect("paint tree node has a fragment");
        // LOCAL to the node's LocalBorderBox transform, as Chromium's
        // decoration rect is relative to the box's PaintOffset.
        let local_paint_offset = node.ExactLocalPaintOffset();
        let mut decoration_area = PaintRect {
            x: local_paint_offset.x,
            y: local_paint_offset.y,
            width: fragment.ViewSize().width,
            height: fragment.ViewSize().height,
        };
        if fragment
            .GetLayoutObject()
            .is_some_and(|object| object.StyleRef().Display() == style_values::EDisplay::kInline)
            && fragment.Style().is_some_and(|style| {
                style.BoxDecorationBreak() == style_values::EBoxDecorationBreak::kSlice
            })
            && fragment.ViewStitchedDecoration().is_some()
        {
            let stitched = fragment.ViewStitchedDecoration().unwrap();
            decoration_area = PaintRect {
                x: local_paint_offset.x + stitched.fragment_origin.x - stitched.fragment_offset.x,
                y: local_paint_offset.y + stitched.fragment_origin.y - stitched.fragment_offset.y,
                width: stitched.size.width,
                height: stitched.size.height,
            };
        }
        decoration_area
    }

    pub fn Bounds(node: &PaintTreeNode<'_>, image: &NinePieceImagePaint) -> PaintRect {
        let decoration_area = Self::ReferenceRect(node);
        PaintRect {
            x: decoration_area.x - image.outsets.left,
            y: decoration_area.y - image.outsets.top,
            width: decoration_area.width + image.outsets.left + image.outsets.right,
            height: decoration_area.height + image.outsets.top + image.outsets.bottom,
        }
    }

    pub fn ReflectionReferenceRect(node: &PaintTreeNode<'_>) -> PaintRect {
        let fragment = node
            .fragment
            .as_deref()
            .expect("paint tree node has a fragment");
        fragment.ViewStitchedDecoration().as_ref().map_or(
            PaintRect {
                x: 0.0,
                y: 0.0,
                width: fragment.ViewSize().width,
                height: fragment.ViewSize().height,
            },
            |stitched| PaintRect {
                x: 0.0,
                y: 0.0,
                width: stitched.size.width,
                height: stitched.size.height,
            },
        )
    }

    fn ReflectionBounds(node: &PaintTreeNode<'_>, image: &NinePieceImagePaint) -> PaintRect {
        let reference = Self::ReflectionReferenceRect(node);
        PaintRect {
            x: reference.x - image.outsets.left,
            y: reference.y - image.outsets.top,
            width: reference.width + image.outsets.left + image.outsets.right,
            height: reference.height + image.outsets.top + image.outsets.bottom,
        }
    }

    /// Lower the private PaintRecord used by BoxReflection into immutable
    /// nine-piece source/tile draws. Unlike CSS mask layers this is always an
    /// alpha mask and is consumed only by the reflected input branch.
    pub fn ResolveReflectionMask(
        node: &PaintTreeNode<'_>,
        image: &NinePieceImagePaint,
    ) -> Vec<PaintReflectionMaskLayer> {
        let fragment = node.fragment.as_deref().expect("reflection mask fragment");
        if !image.is_loaded || !image.can_render {
            return Vec::new();
        }
        // The reflected object's `StyleRef()` (color-scheme, image-rendering,
        // dynamic-range-limit), as NinePieceImagePainter reads it.
        let style = fragment.Style();
        let dark_color_scheme = style.filter(|style| !style.ColorSchemeFlagsIsNormal()).map(|style| {
            u8::from(matches!(
                style.UsedColorScheme(),
                layout_style::style::color_scheme::mojom::blink::ColorScheme::kDark
            ))
        });
        let image_interpolation_quality = style.map_or(
            foundation::InterpolationQuality::kInterpolationMedium,
            |style| style.GetInterpolationQuality(),
        );
        let dynamic_range_limit =
            style.map_or_else(Default::default, |style| *style.GetDynamicRangeLimit());
        let fetched = if image.shader.is_none() {
            FindImage(node, image.resource_id)
        } else {
            None
        };
        if fetched.is_none() && image.shader.is_none() {
            // A pending mask image produces an empty PaintRecord, therefore
            // the reflected SrcIn branch is transparent.
            return Vec::new();
        }
        let source_size = image.image_size;
        if source_size.width <= 0.0
            || source_size.height <= 0.0
            || !source_size.width.is_finite()
            || !source_size.height.is_finite()
        {
            return Vec::new();
        }
        let effective_zoom = f64::from(fragment.GetLayoutObject().map_or(1.0, |object| object.StyleRef().EffectiveZoom()));
        let document_image_container_key = fetched.and_then(|resource| {
            ResolveDocumentImageContainerKey(
                resource,
                Size {
                    width: source_size.width / image.image_resolution_scale * effective_zoom,
                    height: source_size.height / image.image_resolution_scale * effective_zoom,
                },
                effective_zoom,
                node.DocumentResources().map(|resources| &**resources),
                dark_color_scheme,
            )
        });
        let shader = image.shader.as_ref().map(|shader| {
            ResolvePaintShader(
                shader,
                node.DocumentResources().map(|resources| &**resources),
                Offset::default(),
                Some(source_size),
            )
        });
        let grid = NinePieceImageGrid::new(
            image,
            source_size,
            effective_zoom,
            node.PixelSnappedRect(&Self::ReflectionBounds(node, image)),
            Default::default(),
            node.pixel_snap_scale,
        );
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
        PIECES
            .into_iter()
            .filter_map(|piece| {
                let info = grid.GetDrawInfo(piece);
                if !info.is_drawable {
                    return None;
                }
                let tiled = ShouldTile(&info);
                let horizontal = tiled
                    .then(|| {
                        ComputeTileParameters(
                            info.horizontal_rule,
                            info.destination.width,
                            info.source.width * info.tile_scale.x,
                        )
                    })
                    .flatten();
                let vertical = tiled
                    .then(|| {
                        ComputeTileParameters(
                            info.vertical_rule,
                            info.destination.height,
                            info.source.height * info.tile_scale.y,
                        )
                    })
                    .flatten();
                if tiled && (horizontal.is_none() || vertical.is_none()) {
                    return None;
                }
                Some(PaintReflectionMaskLayer {
                    image: fetched.cloned(),
                    document_image_container_key: document_image_container_key.clone(),
                    paint_shader: shader.clone(),
                    image_interpolation_quality,
                    dynamic_range_limit,
                    clip_origin: Offset {
                        x: info.destination.x,
                        y: info.destination.y,
                    },
                    clip_size: Size {
                        width: info.destination.width,
                        height: info.destination.height,
                    },
                    source_origin: Offset {
                        x: info.source.x,
                        y: info.source.y,
                    },
                    source_size: Size {
                        width: info.source.width,
                        height: info.source.height,
                    },
                    tile_origin: Offset {
                        x: info.destination.x + horizontal.as_ref().map_or(0.0, |p| p.phase),
                        y: info.destination.y + vertical.as_ref().map_or(0.0, |p| p.phase),
                    },
                    tile_size: Size {
                        width: horizontal.as_ref().map_or(info.destination.width, |p| {
                            info.source.width * info.tile_scale.x * p.scale_factor
                        }),
                        height: vertical.as_ref().map_or(info.destination.height, |p| {
                            info.source.height * info.tile_scale.y * p.scale_factor
                        }),
                    },
                    repeat_x: tiled && info.horizontal_rule != PaintImageTileRule::kStretch,
                    repeat_y: tiled && info.vertical_rule != PaintImageTileRule::kStretch,
                    tile_spacing: Size {
                        width: horizontal.as_ref().map_or(0.0, |p| p.spacing),
                        height: vertical.as_ref().map_or(0.0, |p| p.spacing),
                    },
                })
            })
            .collect()
    }
}
