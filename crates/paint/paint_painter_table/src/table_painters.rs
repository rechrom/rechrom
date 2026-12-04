#![allow(non_snake_case)]

// Painter family: table. Names only its own family's modules, the
// painter base, paint_artifact, prepaint, layout and value roots; other
// families are reached through the PainterRegistry.
//
// TablePainter reads the table fragment and its live ComputedStyle as
// Chromium does: the collapsed-border model (`TableCollapsedBorders()`,
// `TableCollapsedBordersGeometry()`, the sections' row offsets), the grid
// rect, the column geometries (each column's style is its LayoutBox's
// `StyleRef()`) and the stitched columns rect, all borrowed from the
// resident fragment for the paint walk.

use std::cell::RefCell;

use foundation::{LayoutUnit, To, WritingMode};
use style_values::{EBorderStyle};
use layout::result::{
    BlockBreakToken, FindPreviousBreakToken, FragmentPaintData, IsBreakInside, PhysicalBoxFragment,
    TableBorders,
};
use layout_geometry::geometry::writing_mode_converter::WritingModeConverter;
use layout_style::style::color_scheme::mojom::blink::ColorScheme;
use layout_style::style::computed_style::ComputedStyle;
use layout_style_paint::style_paint_values::{Backgrounds, BorderStyle as PaintBorderStyle, ColorValue};
use layout_style_paint::visited_dependent_color::{ColorLonghand, VisitedDependentColor};
use paint_input_types::layout_input::{BorderLineStyle, Offset, PaintImage, Size};
use paint_input_types::layout_input_types::Color;
use paint_input_types::paint_input::{BackgroundImageLayer, PaintBlendMode};

use crate::background_geometry::{ResolveBackgroundTile, ResolveBackgroundTileSize};
use crate::display_item_id::DisplayItemIdType;
use crate::drawing_recorder::DrawingRecorder;
use crate::paint_auto_dark_mode::{
    ElementRole, GetImageAutoDarkModeForStyle, InvertColorIfNeededForStyle,
};
use crate::paint_context::PaintContext;
use crate::paint_engine::{DisplayItem, DisplayItemType, ResolveDocumentImageContainerKey};
use crate::paint_info::PaintInfo;
use crate::paint_object::FragmentPaintOffset;
use crate::paint_object::PaintObject;
use crate::paint_shader_resolver::ResolvePaintShader;
use crate::PaintRect;

#[inline]
fn Px(value: LayoutUnit) -> f64 {
    value.ToDouble()
}

/// The auto-dark pause PrePaint applied to the painted object: the
/// GraphicsContext's ScopedAutoDarkModeState, not a ComputedStyle value.
fn AutoDarkModePaused(node: PaintObject<'_, '_>) -> bool {
    node.Fragment()
        .is_some_and(|fragment| fragment.AutoDarkModePaused())
}

// cpp: paint/table_painters.cc:20-23
#[derive(Default)]
struct LogicalSize {
    inline_size: f64,
    block_size: f64,
}

// cpp: paint/table_painters.cc:35-233
// TableCollapsedEdge represents collapsed border edge for painting.
#[derive(Clone, Copy)]
struct TableCollapsedEdge<'a> {
    borders: &'a TableBorders,
    edge_index: usize,
    // cache paint properties (.cc:229-231)
    border_width: f64,
    border_style: EBorderStyle,
}

impl<'a> TableCollapsedEdge<'a> {
    const INVALID: usize = usize::MAX;

    // cpp: paint/table_painters.cc:40-44
    fn new(borders: &'a TableBorders, edge_index: usize) -> Self {
        let edge_index = if edge_index < borders.EdgeCount() as usize {
            edge_index
        } else {
            Self::INVALID
        };
        Self::WithIndex(borders, edge_index)
    }

    fn WithIndex(borders: &'a TableBorders, edge_index: usize) -> Self {
        let mut edge = Self {
            borders,
            edge_index,
            border_width: 0.0,
            border_style: EBorderStyle::kNone,
        };
        edge.InitCachedProps();
        edge
    }

    // cpp: paint/table_painters.cc:45-56
    fn offset_from(source: Self, offset: i64) -> Self {
        let edge_index = if offset < 0 && (source.edge_index as u64) < offset.unsigned_abs() {
            Self::INVALID
        } else {
            let index = (source.edge_index as i64).wrapping_add(offset);
            if index < 0 || index as usize >= source.borders.EdgeCount() as usize {
                Self::INVALID
            } else {
                index as usize
            }
        };
        let edge_index = if source.Exists() { edge_index } else { Self::INVALID };
        Self::WithIndex(source.borders, edge_index)
    }

    // cpp: paint/table_painters.cc:61-66
    fn Assign(&mut self, other: Self) {
        self.edge_index = other.edge_index;
        self.border_width = other.border_width;
        self.border_style = other.border_style;
    }

    // cpp: paint/table_painters.cc:68
    fn Exists(&self) -> bool {
        self.edge_index != Self::INVALID
    }

    // cpp: paint/table_painters.cc:70-80
    fn CanPaint(&self) -> bool {
        if !self.Exists() {
            return false;
        }
        if self.border_style == EBorderStyle::kNone || self.border_style == EBorderStyle::kHidden {
            return false;
        }
        self.border_width != 0.0
    }

    // cpp: paint/table_painters.cc:82
    fn BorderStyle(&self) -> EBorderStyle {
        self.border_style
    }

    // cpp: paint/table_painters.cc:84
    fn BorderWidth(&self) -> f64 {
        self.border_width
    }

    // cpp: paint/table_painters.cc:86 (TableBorders::BorderColor,
    // table_borders.cc:254-268: the edge's VisitedDependentColor).
    fn BorderColor(&self) -> foundation::Color {
        self.borders.BorderColor(self.edge_index as u32)
    }

    // cpp: paint/table_painters.cc:88-96
    fn CompareBoxOrder(&self, other_edge_index: usize) -> i32 {
        let box_order = self.borders.BoxOrder(self.edge_index as u32);
        let other_box_order = self.borders.BoxOrder(other_edge_index as u32);
        if box_order < other_box_order {
            return 1;
        }
        if box_order > other_box_order {
            return -1;
        }
        0
    }

    fn EdgesPerRow(&self) -> usize {
        self.borders.EdgesPerRow() as usize
    }

    // cpp: paint/table_painters.cc:98-102
    fn IsInlineAxis(&self) -> bool {
        debug_assert!(self.Exists());
        self.edge_index % self.EdgesPerRow() % 2 != 0
    }

    // cpp: paint/table_painters.cc:104-107
    fn TableColumn(&self) -> usize {
        debug_assert!(self.Exists());
        self.edge_index % self.EdgesPerRow() / 2
    }

    // cpp: paint/table_painters.cc:109-112
    fn TableRow(&self) -> usize {
        debug_assert!(self.Exists());
        self.edge_index / self.EdgesPerRow()
    }

    // cpp: paint/table_painters.cc:114-147
    // Which edge gets to paint the joint intersection?
    // Returns -1 if this edge wins, 1 if other edge wins, 0 if tie.
    fn CompareForPaint(lhs: Self, rhs: Self) -> i32 {
        if lhs.edge_index == rhs.edge_index {
            return 0;
        }
        let lhs_paints = lhs.CanPaint();
        let rhs_paints = rhs.CanPaint();
        if lhs_paints && rhs_paints {
            // Compare widths.
            if lhs.border_width > rhs.border_width {
                return 1;
            } else if lhs.border_width < rhs.border_width {
                return -1;
            }
            // Compare styles. Paint border style comparison for paint has
            // different rules than for winning edge border (hidden does not
            // win).
            if lhs.border_style == rhs.border_style {
                return lhs.CompareBoxOrder(rhs.edge_index);
            }
            if rhs.border_style == EBorderStyle::kHidden {
                return 1;
            }
            if lhs.border_style == EBorderStyle::kHidden {
                return -1;
            }
            if lhs.border_style > rhs.border_style {
                return 1;
            }
            return -1;
        }
        if !lhs_paints && !rhs_paints {
            return 0;
        }
        if !lhs_paints {
            return -1;
        }
        1
    }

    // cpp: paint/table_painters.cc:150-156
    fn EdgeBeforeStartIntersection(&self) -> Self {
        Self::offset_from(*self, if self.IsInlineAxis() { -2 } else { -1 })
    }

    // cpp: paint/table_painters.cc:157-163
    fn EdgeAfterStartIntersection(&self) -> Self {
        Self::offset_from(*self, if self.IsInlineAxis() { 0 } else { 1 })
    }

    // cpp: paint/table_painters.cc:164-170
    fn EdgeOverStartIntersection(&self) -> Self {
        let per_row = self.EdgesPerRow() as i64;
        Self::offset_from(*self, if self.IsInlineAxis() { -(per_row + 1) } else { -per_row })
    }

    // cpp: paint/table_painters.cc:171-177
    fn EdgeUnderStartIntersection(&self) -> Self {
        Self::offset_from(*self, if self.IsInlineAxis() { -1 } else { 0 })
    }

    // cpp: paint/table_painters.cc:178-184
    fn EdgeBeforeEndIntersection(&self) -> Self {
        let per_row = self.EdgesPerRow() as i64;
        Self::offset_from(*self, if self.IsInlineAxis() { 0 } else { per_row - 1 })
    }

    // cpp: paint/table_painters.cc:185-191
    fn EdgeAfterEndIntersection(&self) -> Self {
        let per_row = self.EdgesPerRow() as i64;
        Self::offset_from(*self, if self.IsInlineAxis() { 2 } else { per_row + 1 })
    }

    // cpp: paint/table_painters.cc:192-198
    fn EdgeOverEndIntersection(&self) -> Self {
        let per_row = self.EdgesPerRow() as i64;
        Self::offset_from(*self, if self.IsInlineAxis() { -(per_row - 1) } else { 0 })
    }

    // cpp: paint/table_painters.cc:199-205
    fn EdgeUnderEndIntersection(&self) -> Self {
        let per_row = self.EdgesPerRow() as i64;
        Self::offset_from(*self, if self.IsInlineAxis() { 1 } else { per_row })
    }

    // cpp: paint/table_painters.cc:206-208
    fn EmptyEdge(&self) -> Self {
        Self::new(self.borders, Self::INVALID)
    }

    // cpp: paint/table_painters.cc:210-216
    fn Advance(&mut self) {
        debug_assert!(self.Exists());
        self.edge_index += 1;
        if self.edge_index >= self.borders.EdgeCount() as usize {
            self.edge_index = Self::INVALID;
        }
        self.InitCachedProps();
    }

    // cpp: paint/table_painters.cc:222-230
    fn InitCachedProps(&mut self) {
        if self.edge_index == Self::INVALID {
            self.border_width = 0.0;
            self.border_style = EBorderStyle::kNone;
        } else {
            self.border_width = Px(self.borders.BorderWidth(self.edge_index as u32));
            self.border_style = self.borders.BorderStyle(self.edge_index as u32);
        }
    }
}

// cpp: paint/table_painters.cc:236-334
fn ComputeEdgeJoints(
    edge: TableCollapsedEdge<'_>,
    over_fragmentation_boundary: bool,
    under_fragmentation_boundary: bool,
    start_joint: &mut LogicalSize,
    end_joint: &mut LogicalSize,
    start_wins: &mut bool,
    end_wins: &mut bool,
) {
    *start_wins = false;
    *end_wins = false;
    let mut before = edge.EdgeBeforeStartIntersection();
    let mut after = edge.EdgeAfterStartIntersection();
    let mut over = if over_fragmentation_boundary {
        edge.EmptyEdge()
    } else {
        edge.EdgeOverStartIntersection()
    };
    let mut under = if under_fragmentation_boundary && edge.IsInlineAxis() {
        edge.EmptyEdge()
    } else {
        edge.EdgeUnderStartIntersection()
    };
    let mut inline_compare = TableCollapsedEdge::CompareForPaint(before, after);
    start_joint.block_size = if inline_compare == 1 {
        before.BorderWidth()
    } else {
        after.BorderWidth()
    };
    if over_fragmentation_boundary || (under_fragmentation_boundary && edge.IsInlineAxis()) {
        start_joint.block_size = 0.0;
    }
    let mut block_compare = TableCollapsedEdge::CompareForPaint(over, under);
    start_joint.inline_size = if block_compare == 1 {
        over.BorderWidth()
    } else {
        under.BorderWidth()
    };
    let mut inline_vs_block = TableCollapsedEdge::CompareForPaint(
        if inline_compare == 1 { before } else { after },
        if block_compare == 1 { over } else { under },
    );
    if edge.IsInlineAxis() {
        if inline_vs_block != -1 && inline_compare != 1 {
            *start_wins = true;
        }
    } else if inline_vs_block != 1 && block_compare != 1 {
        *start_wins = true;
    }
    before.Assign(edge.EdgeBeforeEndIntersection());
    after.Assign(edge.EdgeAfterEndIntersection());
    over.Assign(if over_fragmentation_boundary && edge.IsInlineAxis() {
        edge.EmptyEdge()
    } else {
        edge.EdgeOverEndIntersection()
    });
    under.Assign(if under_fragmentation_boundary {
        edge.EmptyEdge()
    } else {
        edge.EdgeUnderEndIntersection()
    });
    inline_compare = TableCollapsedEdge::CompareForPaint(before, after);
    end_joint.block_size = if inline_compare == 1 {
        before.BorderWidth()
    } else {
        after.BorderWidth()
    };
    if (over_fragmentation_boundary && edge.IsInlineAxis()) || under_fragmentation_boundary {
        end_joint.block_size = 0.0;
    }
    block_compare = TableCollapsedEdge::CompareForPaint(over, under);
    end_joint.inline_size = if block_compare == 1 {
        over.BorderWidth()
    } else {
        under.BorderWidth()
    };
    inline_vs_block = TableCollapsedEdge::CompareForPaint(
        if inline_compare == 1 { before } else { after },
        if block_compare == 1 { over } else { under },
    );
    if edge.IsInlineAxis() {
        if inline_vs_block != -1 && inline_compare != -1 {
            *end_wins = true;
        }
    } else if inline_vs_block != 1 && block_compare != -1 {
        *end_wins = true;
    }
}

// WritingModeConverter(style.GetWritingDirection(), outer_size)
// .ToPhysical(LogicalRect) (writing_mode_converter.cc), in the flat f64
// replay space the table painter records in.
fn ToPhysical(
    inline_start: f64,
    block_start: f64,
    inline_size: f64,
    block_size: f64,
    outer_width: f64,
    outer_height: f64,
    style: &ComputedStyle,
) -> PaintRect {
    let writing_direction = style.GetWritingDirection();
    let ltr = writing_direction.IsLtr();
    match writing_direction.GetWritingMode() {
        WritingMode::kHorizontalTb => PaintRect {
            x: if ltr {
                inline_start
            } else {
                outer_width - inline_start - inline_size
            },
            y: block_start,
            width: inline_size,
            height: block_size,
        },
        WritingMode::kVerticalRl | WritingMode::kSidewaysRl => PaintRect {
            x: outer_width - block_start - block_size,
            y: if ltr {
                inline_start
            } else {
                outer_height - inline_start - inline_size
            },
            width: block_size,
            height: inline_size,
        },
        WritingMode::kVerticalLr => PaintRect {
            x: block_start,
            y: if ltr {
                inline_start
            } else {
                outer_height - inline_start - inline_size
            },
            width: block_size,
            height: inline_size,
        },
        WritingMode::kSidewaysLr => PaintRect {
            x: block_start,
            y: if ltr {
                outer_height - inline_start - inline_size
            } else {
                inline_start
            },
            width: block_size,
            height: inline_size,
        },
    }
}

// cpp: paint/table_painters.cc:280-283
fn Intersects(a: &PaintRect, b: &PaintRect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

// cpp: paint/table_painters.cc:285-290
fn IsVisible(node: PaintObject<'_, '_>, rect: &PaintRect) -> bool {
    let Some(cull_rect) = node.cull_rect() else {
        return true;
    };
    Intersects(rect, &cull_rect)
}

// cpp: paint/table_painters.cc:292-309
fn FindImage<'a>(node: PaintObject<'a, '_>, id: u64) -> Option<&'a PaintImage> {
    let resources = node.DocumentResources()?;
    let found = resources.images.iter().find(|image| image.id == id)?;
    if found.width == 0
        || found.height == 0
        || found.resolution_scale <= 0.0
        || !found.resolution_scale.is_finite()
        || found
            .BitmapPixels()
            .is_some_and(|pixels| pixels.len() != found.width as usize * found.height as usize * 4)
    {
        return None;
    }
    Some(found)
}

/// BoxPainterBase's background color and image-layer selection
/// (`BackgroundForPainting`, box_painter_base.rs) for a table part: the
/// part's `VisitedDependentColor(GetCSSPropertyBackgroundColor())`
/// (table_painters.cc:899-900) with the print-economy white replacement of
/// BoxPainterBase::FillLayerInfo, under `PaintAutoDarkMode(style,
/// kBackground)`. A column has no fragment, so no PrePaint auto-dark pause.
fn TablePartBackgroundForPainting(
    table_fragment: &FragmentPaintData,
    style: &ComputedStyle,
    background_images: &[BackgroundImageLayer],
) -> (Color, bool) {
    let color = ColorValue(VisitedDependentColor(style, ColorLonghand::kBackgroundColor, None));
    let (color, paints_background_images) = if table_fragment.paint.IsPrinting()
        && style.PrintColorAdjust() == style_values::EPrintColorAdjust::kEconomy
        && !table_fragment.paint.ShouldPrintBackgrounds()
    {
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
    } else {
        (color, true)
    };
    (
        InvertColorIfNeededForStyle(style, false, color, ElementRole::kBackground),
        paints_background_images,
    )
}

// cpp: paint/table_painters.cc:883-913 (TableCellPainter::
// PaintBackgroundForTablePart for a <col>/<colgroup> table part)
#[allow(clippy::too_many_arguments)]
fn PaintColumnStyle(
    table_node: PaintObject<'_, '_>,
    cell_style: &ComputedStyle,
    context: &RefCell<PaintContext<'_>>,
    info: &PaintInfo<'_, '_>,
    column_node_id: u64,
    style: &ComputedStyle,
    positioning: &PaintRect,
    cell_clip: &PaintRect,
) {
    // `fragment_.Style().Visibility()` of the cell (.cc:888-890).
    if cell_style.Visibility() != style_values::EVisibility::kVisible {
        return;
    }
    let table_fragment = table_node
        .Fragment()
        .expect("table background requires a fragment");
    // `table_part.StyleRef().BackgroundLayers()` (.cc:899-901), resolved at
    // paint time from the column's live ComputedStyle.
    let background_images = Backgrounds(style);
    let (background_color, paints_background_images) =
        TablePartBackgroundForPainting(table_fragment, style, &background_images);
    let background_images = if paints_background_images {
        background_images.as_slice()
    } else {
        &[]
    };
    if (background_color.alpha <= 0.0 && background_images.is_empty())
        || !IsVisible(table_node, cell_clip)
    {
        return;
    }
    let table_zoom = f64::from(table_node.Style().EffectiveZoom());
    let respect_image_orientation = style.ImageOrientation()
        == foundation::RespectImageOrientationEnum::kRespectImageOrientation;
    let color_scheme_flags_is_normal = style.ColorSchemeFlagsIsNormal();
    let used_dark_color_scheme = matches!(style.UsedColorScheme(), ColorScheme::kDark);
    let image_interpolation_quality = style.GetInterpolationQuality();
    let dynamic_range_limit = *style.GetDynamicRangeLimit();
    context.borrow_mut().Append(
        DisplayItem {
            r#type: DisplayItemType::kSave,
            phase: info.phase,
            node_id: column_node_id,
            ..Default::default()
        },
        table_node,
    );
    context.borrow_mut().Append(
        DisplayItem {
            r#type: DisplayItemType::kClipRect,
            phase: info.phase,
            node_id: column_node_id,
            rect: *cell_clip,
            ..Default::default()
        },
        table_node,
    );
    let has_blended_layer = background_images
        .iter()
        .any(|layer: &BackgroundImageLayer| layer.blend_mode != PaintBlendMode::kNormal);
    if has_blended_layer {
        context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kSaveLayerBlend,
                phase: info.phase,
                node_id: column_node_id,
                blend_mode: PaintBlendMode::kNormal,
                ..Default::default()
            },
            table_node,
        );
    }
    if background_color.alpha > 0.0 {
        context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kDrawRect,
                phase: info.phase,
                node_id: column_node_id,
                rect: *cell_clip,
                color: background_color,
                ..Default::default()
            },
            table_node,
        );
    }
    for layer in background_images.iter().rev() {
        if !layer.can_render || (layer.shader.is_none() && layer.resource_id == 0) {
            continue;
        }
        let image = if layer.shader.is_some() {
            None
        } else {
            let Some(image) = FindImage(table_node, layer.resource_id) else {
                continue;
            };
            if info.IsPrivacyPreserving() && !image.is_cors_same_origin {
                continue;
            }
            Some(image)
        };
        let image_orientation = image.map_or(image_resource::ImageOrientation::kDefault, |image| {
            if respect_image_orientation {
                image.orientation
            } else {
                image_resource::ImageOrientation::kDefault
            }
        });
        let tile_size = ResolveBackgroundTileSize(
            layer,
            positioning,
            image,
            image_orientation,
            table_zoom,
        );
        let resolved = ResolveBackgroundTile(layer, positioning, tile_size);
        let tile = resolved.tile_rect;
        let repeat_x = resolved.repeat_x;
        let repeat_y = resolved.repeat_y;
        let bitmap_tile_scale = if let Some(image) = image {
            let (width, height) =
                image_orientation.oriented_size(f64::from(image.width), f64::from(image.height));
            Offset {
                x: tile.width / width,
                y: tile.height / height,
            }
        } else {
            resolved.tile_scale
        };
        let document_image_container_key = image.and_then(|image| {
            ResolveDocumentImageContainerKey(
                image,
                Size {
                    width: tile.width,
                    height: tile.height,
                },
                table_zoom,
                table_node.DocumentResources().map(|resources| &**resources),
                (!color_scheme_flags_is_normal)
                    .then_some(u8::from(used_dark_color_scheme)),
            )
        });
        if let Some(shader) = layer.shader.as_ref() {
            let mut item = DisplayItem {
                r#type: if repeat_x || repeat_y {
                    DisplayItemType::kDrawTiledGradient
                } else {
                    DisplayItemType::kDrawGradientRect
                },
                phase: info.phase,
                node_id: column_node_id,
                rect: if repeat_x || repeat_y {
                    *cell_clip
                } else {
                    tile
                },
                tile_rect: tile,
                repeat_x,
                repeat_y,
                background_repeat_x: resolved.rule_x,
                background_repeat_y: resolved.rule_y,
                blend_mode: layer.blend_mode,
                tile_scale: resolved.tile_scale,
                tile_spacing: resolved.tile_spacing,
                ..Default::default()
            };
            item.paint_shader = Some(ResolvePaintShader(
                shader,
                table_node.DocumentResources().map(|resources| &**resources),
                Offset {
                    x: tile.x,
                    y: tile.y,
                },
                Some(Size {
                    width: tile.width,
                    height: tile.height,
                }),
            ));
            context.borrow_mut().Append(item, table_node);
        } else if repeat_x || repeat_y {
            let image = image.expect("bitmap column background requires image");
            let (source_width, source_height) =
                image_orientation.oriented_size(f64::from(image.width), f64::from(image.height));
            let source_rect = PaintRect {
                x: 0.0,
                y: 0.0,
                width: source_width,
                height: source_height,
            };
            let use_dark_mode_for_image = GetImageAutoDarkModeForStyle(
                style,
                table_node
                    .DocumentResources()
                    .map_or(1.0, |resources| resources.layout_zoom_factor),
                *cell_clip,
                source_rect,
                ElementRole::kBackground,
            )
            .ShouldUseRasterDarkMode();
            context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawTiledImage,
                    phase: info.phase,
                    node_id: column_node_id,
                    rect: *cell_clip,
                    source_rect,
                    tile_rect: tile,
                    resource_id: image.id,
                    image_interpolation_quality,
                    dynamic_range_limit,
                    image_orientation,
                    use_dark_mode_for_image,
                    document_image_container_key: document_image_container_key.clone(),
                    repeat_x,
                    repeat_y,
                    background_repeat_x: resolved.rule_x,
                    background_repeat_y: resolved.rule_y,
                    blend_mode: layer.blend_mode,
                    tile_scale: bitmap_tile_scale,
                    tile_spacing: resolved.tile_spacing,
                    ..Default::default()
                },
                table_node,
            );
        } else {
            let image = image.expect("bitmap column background requires image");
            let (source_width, source_height) =
                image_orientation.oriented_size(f64::from(image.width), f64::from(image.height));
            let source_rect = PaintRect {
                x: 0.0,
                y: 0.0,
                width: source_width,
                height: source_height,
            };
            let use_dark_mode_for_image = GetImageAutoDarkModeForStyle(
                style,
                table_node
                    .DocumentResources()
                    .map_or(1.0, |resources| resources.layout_zoom_factor),
                tile,
                source_rect,
                ElementRole::kBackground,
            )
            .ShouldUseRasterDarkMode();
            context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawImageRect,
                    phase: info.phase,
                    node_id: column_node_id,
                    rect: tile,
                    source_rect,
                    resource_id: image.id,
                    image_interpolation_quality,
                    dynamic_range_limit,
                    image_orientation,
                    use_dark_mode_for_image,
                    document_image_container_key,
                    background_repeat_x: resolved.rule_x,
                    background_repeat_y: resolved.rule_y,
                    blend_mode: layer.blend_mode,
                    tile_scale: bitmap_tile_scale,
                    tile_spacing: resolved.tile_spacing,
                    ..Default::default()
                },
                table_node,
            );
        }
    }
    if has_blended_layer {
        context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kRestore,
                phase: info.phase,
                node_id: column_node_id,
                ..Default::default()
            },
            table_node,
        );
    }
    context.borrow_mut().Append(
        DisplayItem {
            r#type: DisplayItemType::kRestore,
            phase: info.phase,
            node_id: column_node_id,
            ..Default::default()
        },
        table_node,
    );
}

// cpp: paint/table_painters.cc:433-497
fn DrawEdge(
    node: PaintObject<'_, '_>,
    context: &RefCell<PaintContext<'_>>,
    info: &PaintInfo<'_, '_>,
    edge: TableCollapsedEdge<'_>,
    rect: PaintRect,
) {
    let border_color = ColorValue(edge.BorderColor());
    if rect.width <= 0.0 || rect.height <= 0.0 || border_color.alpha <= 0.0 || !IsVisible(node, &rect)
    {
        return;
    }
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    // `fragment_.Style()` of the table (table_painters.cc:533-534,701-706).
    let table_style = node.Style();
    let horizontal = edge.IsInlineAxis() == table_style.IsHorizontalWritingMode();
    let style: BorderLineStyle = PaintBorderStyle(edge.BorderStyle());
    // AutoDarkMode(PaintAutoDarkMode(fragment_.Style(), kBorder)) (.cc:533).
    let color = InvertColorIfNeededForStyle(
        table_style,
        AutoDarkModePaused(node),
        border_color,
        ElementRole::kBorder,
    );
    let thickness = if horizontal { rect.height } else { rect.width };
    if matches!(style, BorderLineStyle::kDashed | BorderLineStyle::kDotted) {
        let line = if horizontal {
            PaintRect {
                x: rect.x,
                y: rect.y + rect.height / 2.0,
                width: rect.width,
                height: 0.0,
            }
        } else {
            PaintRect {
                x: rect.x + rect.width / 2.0,
                y: rect.y,
                width: 0.0,
                height: rect.height,
            }
        };
        let mut item = DisplayItem {
            r#type: DisplayItemType::kStrokeLine,
            phase: info.phase,
            node_id: fragment.ViewNodeId(),
            rect: line,
            color,
            line_style: style,
            stroke_width: thickness,
            ..Default::default()
        };
        if style == BorderLineStyle::kDashed {
            item.dash_intervals = vec![3.0 * thickness, 3.0 * thickness];
        } else {
            item.dash_intervals = vec![0.0, 2.0 * thickness];
            item.round_cap = true;
        }
        context.borrow_mut().Append(item, node);
        return;
    }
    if style == BorderLineStyle::kDouble && thickness >= 3.0 {
        let band = thickness / 3.0;
        let bands = if horizontal {
            [
                PaintRect {
                    x: rect.x,
                    y: rect.y,
                    width: rect.width,
                    height: band,
                },
                PaintRect {
                    x: rect.x,
                    y: rect.y + 2.0 * band,
                    width: rect.width,
                    height: band,
                },
            ]
        } else {
            [
                PaintRect {
                    x: rect.x,
                    y: rect.y,
                    width: band,
                    height: rect.height,
                },
                PaintRect {
                    x: rect.x + 2.0 * band,
                    y: rect.y,
                    width: band,
                    height: rect.height,
                },
            ]
        };
        for band_rect in bands {
            context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawRect,
                    phase: info.phase,
                    node_id: fragment.ViewNodeId(),
                    rect: band_rect,
                    color,
                    line_style: style,
                    stroke_width: thickness,
                    ..Default::default()
                },
                node,
            );
        }
        return;
    }
    context.borrow_mut().Append(
        DisplayItem {
            r#type: DisplayItemType::kDrawRect,
            phase: info.phase,
            node_id: fragment.ViewNodeId(),
            rect,
            color,
            line_style: style,
            stroke_width: thickness,
            ..Default::default()
        },
        node,
    );
}

// cpp: paint/table_painters.cc:468-476
fn StartSection(table: &PhysicalBoxFragment) -> Option<*const layout::result::PhysicalFragment> {
    table
        .Children()
        .iter()
        .find(|child| child.IsTableSection())
        .map(|child| child.get())
}

// cpp: paint/table_painters.cc:478-488
fn EndSection(table: &PhysicalBoxFragment) -> Option<*const layout::result::PhysicalFragment> {
    table
        .Children()
        .iter()
        .rev()
        .find(|child| child.IsTableSection())
        .map(|child| child.get())
}

// cpp: paint/table_painters.cc:490-501
fn IsStartRowFragmented(section: &PhysicalBoxFragment) -> bool {
    for child in section.Children() {
        if !child.IsTableRow() {
            continue;
        }
        let row = unsafe { &*To::<PhysicalBoxFragment>(child.get()) };
        return IsBreakInside(FindPreviousBreakToken(row));
    }
    false
}

// cpp: paint/table_painters.cc:503-513
fn IsEndRowFragmented(section: &PhysicalBoxFragment) -> bool {
    for child in section.Children().iter().rev() {
        if !child.IsTableRow() {
            continue;
        }
        let break_token = To::<BlockBreakToken>(child.GetBreakToken());
        return IsBreakInside(break_token) && !unsafe { &*break_token }.IsAtBlockEnd();
    }
    false
}

/// The painted table's box fragment (`fragment_` of TablePainter).
fn TableFragment<'n>(node: PaintObject<'n, '_>) -> Option<&'n PhysicalBoxFragment> {
    node.SourceCursor()?
        .BoxFragment()
        .filter(|fragment| fragment.IsTable())
}

// cpp: paint/table_painters.h:10-22
pub struct TablePainter<'n, 'f, 'c, 'o> {
    node: PaintObject<'n, 'f>,
    context: &'c RefCell<PaintContext<'o>>,
}

impl<'n, 'f, 'c, 'o> TablePainter<'n, 'f, 'c, 'o> {
    // cpp: paint/table_painters.h:12-13
    pub fn new(node: PaintObject<'n, 'f>, context: &'c RefCell<PaintContext<'o>>) -> Self {
        Self { node, context }
    }

    // cpp: paint/table_painters.h:15
    // cpp: paint/table_painters.cc:421-429 (the grid rect TablePainter::
    // PaintBoxDecorationBackground paints the table background on:
    // `WritingModeConverter(fragment_.Style().GetWritingDirection(),
    // fragment_.Size()).ToPhysical(fragment_.TableGridRect())`).
    pub fn DecorationRect(node: PaintObject<'_, '_>) -> PaintRect {
        let fragment = node
            .Fragment()
            .expect("paint tree node has a fragment");
        let paint_offset = FragmentPaintOffset(node);
        let Some(table) = TableFragment(node) else {
            return PaintRect {
                x: paint_offset.x,
                y: paint_offset.y,
                width: fragment.ViewSize().width,
                height: fragment.ViewSize().height,
            };
        };
        let grid = WritingModeConverter::new(node.Style().GetWritingDirection(), table.Size())
            .ToPhysicalRect(table.TableGridRect());
        PaintRect {
            x: paint_offset.x + Px(grid.offset.left),
            y: paint_offset.y + Px(grid.offset.top),
            width: Px(grid.size.width),
            height: Px(grid.size.height),
        }
    }

    // cpp: paint/table_painters.h:16
    // cpp: paint/table_painters.cc:436-466 (the <colgroup>/<col> part of
    // TablePainter::PaintBoxDecorationBackground), with
    // TableSectionPainter / TableRowPainter::PaintColumnsBackground
    // (.cc:768-868) reaching every cell.
    pub fn PaintColumnBackgrounds(&self, info: &PaintInfo<'c, 'o>) {
        fn collect_cells<'n, 'f>(
            parent: PaintObject<'n, 'f>,
            cells: &mut Vec<(PaintObject<'n, 'f>, &'n PhysicalBoxFragment)>,
        ) {
            for child in parent.Children() {
                match child.SourceCursor().and_then(|cursor| cursor.BoxFragment()) {
                    Some(cell) if cell.IsTableCell() => cells.push((child, cell)),
                    _ => collect_cells(child, cells),
                }
            }
        }
        let Some(cursor) = self.node.SourceCursor() else {
            return;
        };
        let Some(column_geometries) = cursor.TableColumnGeometries() else {
            return;
        };
        if column_geometries.is_empty() {
            return;
        }
        // ComputeColumnsRect(fragment_) (.cc:336-401, 452-453).
        let Some(columns) = cursor.TableColumnsRect() else {
            return;
        };
        let paint_offset = FragmentPaintOffset(self.node);
        let columns_rect = PaintRect {
            x: paint_offset.x + Px(columns.offset.left),
            y: paint_offset.y + Px(columns.offset.top),
            width: Px(columns.size.width),
            height: Px(columns.size.height),
        };
        if columns_rect.width <= 0.0 || columns_rect.height <= 0.0 {
            return;
        }
        let mut cells = Vec::new();
        collect_cells(self.node, &mut cells);
        let style = self.node.Style();
        let logical_block_size = if style.IsHorizontalWritingMode() {
            columns_rect.height
        } else {
            columns_rect.width
        };
        for column_geometry in column_geometries.iter() {
            if column_geometry.span == 0 || column_geometry.inline_size <= LayoutUnit::default() {
                continue;
            }
            // `*column_geometry.node.GetLayoutBox()` (.cc:866): the table
            // part whose `StyleRef()` paints. Anonymous columns have no DOM
            // node to record under and are skipped.
            let Some(column_box) = (unsafe { column_geometry.node.GetLayoutBox().as_ref() }) else {
                continue;
            };
            // LayoutObject::GetNode(): the column's real node_.
            let Some(column_node) = column_box.DOMNodeHandle() else {
                continue;
            };
            let column_node_id = column_node.Id();
            let column_style = column_box.StyleRef();
            let start_column = column_geometry.start_column as usize;
            let span = column_geometry.span as usize;
            let mut positioning = ToPhysical(
                Px(column_geometry.inline_offset),
                0.0,
                Px(column_geometry.inline_size),
                logical_block_size,
                columns_rect.width,
                columns_rect.height,
                style,
            );
            positioning.x += columns_rect.x;
            positioning.y += columns_rect.y;
            for &(cell, cell_fragment) in &cells {
                let cell_column = cell_fragment.TableCellColumnIndex() as usize;
                if cell_column < start_column || cell_column >= start_column.wrapping_add(span) {
                    continue;
                }
                let cell_offset = FragmentPaintOffset(cell);
                let cell_size = cell_fragment.Size();
                let cell_clip = PaintRect {
                    x: cell_offset.x,
                    y: cell_offset.y,
                    width: Px(cell_size.width),
                    height: Px(cell_size.height),
                };
                PaintColumnStyle(
                    self.node,
                    cell.Style(),
                    self.context,
                    info,
                    column_node_id,
                    column_style,
                    &positioning,
                    &cell_clip,
                );
            }
        }
    }

    // cpp: paint/table_painters.h:17
    // cpp: paint/table_painters.cc:518-708
    pub fn PaintCollapsedBorders(&self, info: &PaintInfo<'c, 'o>) {
        let Some(cursor) = self.node.SourceCursor() else {
            return;
        };
        let Some(collapsed_borders) = cursor.TableCollapsedBorders() else {
            return;
        };
        let Some(collapsed_borders_geometry) = cursor.TableCollapsedBordersGeometry() else {
            return;
        };
        let Some(table) = TableFragment(self.node) else {
            return;
        };
        let edges_per_row = collapsed_borders.EdgesPerRow() as usize;
        if edges_per_row == 0
            || collapsed_borders.EdgeCount() == 0
            || collapsed_borders_geometry.columns.is_empty()
            || !table
                .Children()
                .iter()
                .any(|child| child.IsTableSection())
        {
            return;
        }
        let paint_offset = FragmentPaintOffset(self.node);
        // TablePainter::PaintCollapsedBorders (.cc:532): one LayoutTable
        // drawing for the phase, containing all edges and section fragments.
        // The specialized kTableCollapsedBorders type is not used here.
        let _drawing = DrawingRecorder::new(
            self.context,
            self.node,
            DisplayItemIdType::PaintPhaseToDrawingType(info.phase),
            Self::DecorationRect(self.node),
        );
        let columns = &collapsed_borders_geometry.columns;
        let total_row_count = collapsed_borders.EdgeCount() as usize / edges_per_row;

        let start_section = StartSection(table);
        let end_section = EndSection(table);

        // We paint collapsed-borders section-by-section for fragmentation
        // purposes. This means that we need to track the final row we've
        // painted in each section to avoid double painting.
        let mut previous_painted_row: Option<usize> = None;

        for child in table.Children() {
            if !child.IsTableSection() {
                continue;
            }
            let section = unsafe { &*To::<PhysicalBoxFragment>(child.get()) };
            let Some(section_start_row) = section.TableSectionStartRowIndex() else {
                continue;
            };
            let section_start_row = section_start_row as usize;
            let Some(section_row_offsets) = section.TableSectionRowOffsets() else {
                continue;
            };
            if section_row_offsets.is_empty() || section_start_row > usize::MAX / edges_per_row {
                continue;
            }
            let start_edge_index = section_start_row * edges_per_row;

            // Determine if we have (table) content in the next/previous
            // fragmentainer. We'll use this information to paint "half"
            // borders if required.
            let has_previous_fragmentainer =
                start_section == Some(child.get()) && section_start_row > 0;
            let has_next_fragmentainer = end_section == Some(child.get())
                && section_start_row.wrapping_add(section_row_offsets.len()) < total_row_count;

            // If our row was fragmented we skip painting the borders at that
            // edge.
            let start_row_fragmented = IsStartRowFragmented(section);
            let end_row_fragmented = IsEndRowFragmented(section);

            let section_size = section.Size();
            let section_offset = child.Offset();

            let mut edge = TableCollapsedEdge::new(collapsed_borders, start_edge_index);
            while edge.Exists() {
                let table_row = edge.TableRow();
                if table_row < section_start_row {
                    edge.Advance();
                    continue;
                }
                let fragment_row = table_row - section_start_row;
                // Check if we've exhausted the rows in this section.
                if fragment_row >= section_row_offsets.len() {
                    // Store the final row which we painted (if it wasn't
                    // fragmented).
                    previous_painted_row = if end_row_fragmented || table_row == 0 {
                        None
                    } else {
                        Some(table_row - 1)
                    };
                    break;
                }
                if !edge.CanPaint() {
                    edge.Advance();
                    continue;
                }
                let column = edge.TableColumn();
                if column >= columns.len() {
                    edge.Advance();
                    continue;
                }
                let is_start_row = fragment_row == 0;
                let start_fragmented = is_start_row && start_row_fragmented;
                let start_at_boundary = is_start_row && has_previous_fragmentainer;
                let row_start = Px(section_row_offsets[fragment_row]);
                let column_start = Px(columns[column]);
                let mut inline_start;
                let mut block_start;
                let mut inline_size;
                let mut block_size;
                if edge.IsInlineAxis() {
                    // NOTE: This crash has been observed, but we aren't able
                    // to find a reproducible testcase. See: crbug.com/1179369.
                    if column + 1 >= columns.len() {
                        edge.Advance();
                        continue;
                    }
                    // Check if we have painted this inline border in a
                    // previous section.
                    if previous_painted_row == Some(table_row) {
                        edge.Advance();
                        continue;
                    }
                    let is_end_row = fragment_row == section_row_offsets.len() - 1;
                    let end_fragmented = is_end_row && end_row_fragmented;
                    let end_at_boundary = is_end_row && has_next_fragmentainer;
                    // If the current row has been fragmented, omit the inline
                    // border.
                    if start_fragmented || end_fragmented {
                        edge.Advance();
                        continue;
                    }
                    inline_start = column_start;
                    inline_size = Px(columns[column + 1]) - column_start;
                    block_start = if start_at_boundary {
                        row_start
                    } else {
                        row_start - edge.BorderWidth() / 2.0
                    };
                    block_size = if start_at_boundary || end_at_boundary {
                        edge.BorderWidth() / 2.0
                    } else {
                        edge.BorderWidth()
                    };
                    let mut start_joint = LogicalSize::default();
                    let mut end_joint = LogicalSize::default();
                    let mut start_wins = false;
                    let mut end_wins = false;
                    ComputeEdgeJoints(
                        edge,
                        start_at_boundary,
                        end_at_boundary,
                        &mut start_joint,
                        &mut end_joint,
                        &mut start_wins,
                        &mut end_wins,
                    );
                    if start_wins {
                        inline_start -= start_joint.inline_size / 2.0;
                        inline_size += start_joint.inline_size / 2.0;
                    } else {
                        inline_start += start_joint.inline_size / 2.0;
                        inline_size -= start_joint.inline_size / 2.0;
                    }
                    inline_size +=
                        (if end_wins { 1.0 } else { -1.0 }) * end_joint.inline_size / 2.0;
                } else {
                    // Check if this block border exists in this section.
                    if fragment_row + 1 >= section_row_offsets.len() {
                        edge.Advance();
                        continue;
                    }
                    let is_end_row = fragment_row + 1 == section_row_offsets.len() - 1;
                    let end_fragmented = is_end_row && end_row_fragmented;
                    let end_at_boundary = is_end_row && has_next_fragmentainer;
                    block_start = row_start;
                    block_size = Px(section_row_offsets[fragment_row + 1]) - row_start;
                    inline_start = column_start - edge.BorderWidth() / 2.0;
                    inline_size = edge.BorderWidth();
                    let mut start_joint = LogicalSize::default();
                    let mut end_joint = LogicalSize::default();
                    let mut start_wins = false;
                    let mut end_wins = false;
                    ComputeEdgeJoints(
                        edge,
                        start_at_boundary,
                        end_at_boundary,
                        &mut start_joint,
                        &mut end_joint,
                        &mut start_wins,
                        &mut end_wins,
                    );
                    // No adjustment where the row was start / end fragmented:
                    // there isn't a joint there.
                    if !start_fragmented {
                        if start_wins {
                            block_start -= start_joint.block_size / 2.0;
                            block_size += start_joint.block_size / 2.0;
                        } else {
                            block_start += start_joint.block_size / 2.0;
                            block_size -= start_joint.block_size / 2.0;
                        }
                    }
                    if !end_fragmented {
                        block_size +=
                            (if end_wins { 1.0 } else { -1.0 }) * end_joint.block_size / 2.0;
                    }
                }
                // WritingModeConverter(fragment_.Style().GetWritingDirection(),
                // section.Size()).ToPhysical(logical_border_rect) (.cc:576-577,
                // 696-699).
                let mut rect = ToPhysical(
                    inline_start,
                    block_start,
                    inline_size,
                    block_size,
                    Px(section_size.width),
                    Px(section_size.height),
                    self.node.Style(),
                );
                rect.x += paint_offset.x + Px(section_offset.left);
                rect.y += paint_offset.y + Px(section_offset.top);
                DrawEdge(self.node, self.context, info, edge, rect);
                edge.Advance();
            }
        }
    }
}
