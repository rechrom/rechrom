#![allow(non_snake_case)]

// Painter family: box. Names only its own family's modules, the
// painter base, paint_artifact, prepaint, layout and value roots; other
// families are reached through the PainterRegistry.

use std::cell::RefCell;
use std::sync::Arc;

use paint_artifact::paint_property_tree::{PropertyTreeState, TransformPaintPropertyNode};

use layout::result::{OverflowControlsPaintView, ScrollbarPaintAxis};
use layout::values::ResizerHitTestType;
use paint_input_types::layout_input::{Offset, PaintPathCommand, PaintPathVerb, Size};
use paint_input_types::layout_input_types::{
    Color, ScrollbarArrowButtonPaint, ScrollbarArrowGlyphPaint,
};
use paint_input_types::paint_input::{PaintCornerRadii, PaintCornerRadius};

use crate::paint_object::FragmentPaintOffset;
use crate::box_painter_base::IsVisible;
use crate::object_painter::GetHitTestOpaqueness;
use crate::display_item_id::{DisplayItemId, DisplayItemIdType};
use crate::drawing_recorder::DrawingRecorder;
use crate::fragment_style::{FragmentStyle, InvertColorIfNeededForFragment};
use crate::paint_auto_dark_mode::ElementRole;
use crate::paint_chunker::DisplayItemClientInfo;
use crate::paint_context::PaintContext;
use paint_artifact::ScopedPaintChunkProperties;
#[allow(unused_imports)]
use paint_painter_base::ObjectPaintChunkProperties;
use crate::paint_engine::{DisplayItem, DisplayItemType};
use crate::paint_info::PaintInfo;
use crate::paint_object::PaintObject;
use crate::{PaintPhase, PaintRect};

/// The DisplayItemClient facts of the scroll corner (ScrollCornerDisplayItem
/// Client, read from the live PaintLayerScrollableArea; id 0 without one).
fn ScrollCornerClient(controls: &OverflowControlsPaintView<'_>) -> (u64, DisplayItemClientInfo) {
    let (id, state) = controls.ScrollCornerClient();
    (
        id,
        DisplayItemClientInfo {
            is_cacheable: state.is_cacheable,
            invalidation_reason: state.invalidation_reason,
            is_just_created: state.is_just_created,
        },
    )
}

// Source: core/paint/scrollable_area_painter.cc:233-250.
fn ShouldPaintOverflowControls(
    node: PaintObject<'_, '_>,
    should_paint_as_overlay: bool,
    phase: PaintPhase,
) -> bool {
    if should_paint_as_overlay {
        // Source: scrollable_area_painter.cc:240-247. A self-painting layer or
        // a scroller explicitly reparented by PaintLayerStackingNode uses the
        // overlay-controls phase. Ordinary non-self-painting scrollers stay in
        // foreground.
        if node.is_self_painting_layer() || node.needs_reorder_overlay_overflow_controls() {
            phase == PaintPhase::kOverlayOverflowControls
        } else {
            phase == PaintPhase::kForeground
        }
    } else {
        paint_artifact::paint_phase::ShouldPaintSelfBlockBackground(phase)
    }
}

// Source: core/paint/scrollable_area_painter.cc:105-108. Resizer geometry is
// pixel-snapped in Layout; only the fragment paint offset is rounded here, as
// Chromium's current TODO explicitly requires.
fn AbsoluteRoundedRect(node: PaintObject<'_, '_>, offset: Offset, size: Size) -> PaintRect {
    PaintRect {
        x: FragmentPaintOffset(node).x.round() + offset.x,
        y: FragmentPaintOffset(node).y.round() + offset.y,
        width: size.width,
        height: size.height,
    }
}

// Source: core/paint/scrollable_area_painter.cc PaintOverflowControls: the
// FragmentData's ObjectPaintProperties::OverflowControlsClip, entered over
// the box's LocalBorderBoxProperties. `None` when the box has no such clip.
fn OverflowControlsProperties(node: PaintObject<'_, '_>) -> Option<PropertyTreeState> {
    node.overflow_controls_properties()
}

// Source: core/paint/scrollable_area_painter.cc PaintScrollbar: the
// FragmentData's Horizontal/VerticalScrollbarEffect, entered inside the
// overflow-controls clip scope. `None` when the axis has no effect node.
fn ScrollbarProperties(node: PaintObject<'_, '_>, horizontal: bool) -> Option<PropertyTreeState> {
    if horizontal {
        node.horizontal_scrollbar_properties()
    } else {
        node.vertical_scrollbar_properties()
    }
}

// Source: core/paint/fragment_data.cc:67-87 ContentsTransform.
fn ContentsTransform(node: PaintObject<'_, '_>) -> Arc<TransformPaintPropertyNode> {
    match node.FragmentData() {
        Some(data) => data.ContentsTransform(),
        None => node.contents_properties().transform,
    }
}

// Source: core/paint/scrollable_area_painter.cc:380-391.
fn ScrollbarHitTestOpaqueness(
    fragment: &layout::result::FragmentPaintData,
    theme_disallows_hit_test: bool,
) -> crate::paint_engine::PaintHitTestOpaqueness {
    if theme_disallows_hit_test {
        return crate::paint_engine::PaintHitTestOpaqueness::Transparent;
    }
    match GetHitTestOpaqueness(fragment) {
        // A scrollbar is opaque to hit testing whenever its host is visible
        // to hit testing; cc relies on this for non-solid-color layers.
        crate::paint_engine::PaintHitTestOpaqueness::Mixed => {
            crate::paint_engine::PaintHitTestOpaqueness::Opaque
        }
        value => value,
    }
}

// A button in the scrollbar's own space, as cc's ScrollbarLayerDelegate
// reads the theme rects (offset by -scrollbar.Location(),
// scrollbar_layer_delegate.cc:117-131) and PaintTrackAndButtons paints
// into the layer's bounds.
fn RelativeToScrollbar(button: &ScrollbarArrowButtonPaint, origin: Offset) -> ScrollbarArrowButtonPaint {
    let relative = |p: Offset| Offset {
        x: p.x - origin.x,
        y: p.y - origin.y,
    };
    ScrollbarArrowButtonPaint {
        offset: relative(button.offset),
        arrow: button.arrow.map(|arrow| arrow.map(relative)),
        arrow_glyph: button.arrow_glyph.map(|glyph| ScrollbarArrowGlyphPaint {
            origin: relative(glyph.origin),
            ..glyph
        }),
        ..*button
    }
}

fn ResizerPath(points: [(f64, f64); 4]) -> Vec<PaintPathCommand> {
    [
        (PaintPathVerb::kMoveTo, points[0]),
        (PaintPathVerb::kLineTo, points[1]),
        (PaintPathVerb::kMoveTo, points[2]),
        (PaintPathVerb::kLineTo, points[3]),
    ]
    .into_iter()
    .map(|(verb, (x, y))| PaintPathCommand {
        verb,
        point: Offset { x, y },
        ..PaintPathCommand::default()
    })
    .collect()
}

// Source: core/paint/scrollable_area_painter.cc:116-216.
fn PlatformResizerPaths(
    rect: PaintRect,
    paint_scale: f64,
    on_left: bool,
) -> (Vec<PaintPathCommand>, Vec<PaintPathCommand>, f64) {
    let mut points = [(0.0, 0.0); 4];
    if foundation::RuntimeEnabledFeatures::TextAreaResizerFixedSizeEnabled() {
        let default_spacing = (2.0 * paint_scale).round() as i32;
        let default_size = (7.0 * paint_scale).round() as i32;
        let width = rect.width as i32;
        let height = rect.height as i32;
        let spacing_x = if width > 0 {
            default_spacing.min(width / 4).max(1)
        } else {
            0
        };
        let spacing_y = if height > 0 {
            default_spacing.min(height / 4).max(1)
        } else {
            0
        };
        let size_x = default_size.min(width - spacing_x).max(1);
        let size_y = default_size.min(height - spacing_y).max(1);
        let spacing = f64::from(spacing_x.min(spacing_y));
        let size_large = f64::from(size_x.min(size_y));
        let size_small = (size_large / 2.0).floor().max(1.0);
        if on_left {
            points[0].0 = rect.x + spacing;
            points[1].0 = rect.x + spacing + size_large;
            points[2].0 = points[0].0;
            points[3].0 = rect.x + spacing + size_small;
        } else {
            points[0].0 = rect.x + rect.width - spacing;
            points[1].0 = rect.x + rect.width - (spacing + size_large);
            points[2].0 = points[0].0;
            points[3].0 = rect.x + rect.width - (spacing + size_small);
        }
        points[0].1 = rect.y + rect.height - (spacing + size_large);
        points[1].1 = rect.y + rect.height - spacing;
        points[2].1 = rect.y + rect.height - (spacing + size_small);
        points[3].1 = points[1].1;
    } else {
        let edge_offset = paint_scale.ceil();
        if on_left {
            points[0].0 = rect.x + edge_offset;
            points[1].0 = rect.x + rect.width - (rect.width as i32 / 2) as f64;
            points[2].0 = points[0].0;
            points[3].0 = rect.x + rect.width - (rect.width as i32 * 3 / 4) as f64;
        } else {
            points[0].0 = rect.x + rect.width - edge_offset;
            points[1].0 = rect.x + (rect.width as i32 / 2) as f64;
            points[2].0 = points[0].0;
            points[3].0 = rect.x + (rect.width as i32 * 3 / 4) as f64;
        }
        points[0].1 = rect.y + (rect.height as i32 / 2) as f64;
        points[1].1 = rect.y + rect.height - edge_offset;
        points[2].1 = rect.y + (rect.height as i32 * 3 / 4) as f64;
        points[3].1 = points[1].1;
    }
    let offset = paint_scale.ceil();
    let horizontal_offset = if on_left { -offset } else { offset };
    let light = [
        (points[0].0, points[0].1 + offset),
        (points[1].0 + horizontal_offset, points[1].1),
        (points[2].0, points[2].1 + offset),
        (points[3].0 + horizontal_offset, points[3].1),
    ];
    (ResizerPath(points), ResizerPath(light), offset)
}

// Source: core/paint/scrollable_area_painter.h:24-64.
pub struct ScrollableAreaPainter<'n, 'f, 'c, 'o> {
    node: PaintObject<'n, 'f>,
    context: &'c RefCell<PaintContext<'o>>,
}

impl<'n, 'f, 'c, 'o> ScrollableAreaPainter<'n, 'f, 'c, 'o> {
    // Source: core/paint/scrollable_area_painter.h:28-30.
    pub fn new(node: PaintObject<'n, 'f>, context: &'c RefCell<PaintContext<'o>>) -> Self {
        Self { node, context }
    }

    // Source: core/paint/scrollable_area_painter.h:34-37.
    // Source: core/paint/scrollable_area_painter.cc:218-446. Every control
    // is read from the box's live PaintLayerScrollableArea and its Scrollbar
    // objects when it is recorded.
    pub fn PaintOverflowControls(&self, info: &PaintInfo<'c, 'o>) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        // Source: ScrollableAreaPainter::PaintOverflowControls
        // (scrollable_area_painter.cc). The phase test reads
        // ShouldOverflowControlsPaintAsOverlay() from the scrollable area
        // before any control geometry is read or recorded.
        let Some(controls) = fragment.OverflowControls() else {
            return;
        };
        if !ShouldPaintOverflowControls(
            self.node,
            controls.ShouldOverflowControlsPaintAsOverlay(),
            info.phase,
        ) {
            return;
        }
        let theme = controls.Theme();
        let uses_overlay_scrollbars = controls.HasOverlayScrollbars();
        let rounded_thumb = theme.uses_fluent_scrollbars
            || (uses_overlay_scrollbars && theme.rounded_overlay_thumb_dip.is_some());
        let _border_properties = OverflowControlsProperties(self.node)
            .map(|state| ScopedPaintChunkProperties::state(self.context, state))
            .or_else(|| {
                Some(ScopedPaintChunkProperties::properties_only(
                    self.context,
                    self.node,
                ))
            });
        // Source: scrollable_area_painter.cc PaintScrollbar: the scrollbar
        // display item names the box's scroll translation; Rechrom passes
        // FragmentData::ContentsTransform (fragment_data.cc:67-87), which is
        // that ScrollTranslation for a scroller.
        let scroll_translation = ContentsTransform(self.node);
        let paint_axis = |axis: &ScrollbarPaintAxis| {
            // Source: scrollable_area_painter.cc:312-324. Overlay scrollbars
            // are suppressed while printing, and every control is culled in
            // its rounded paint-offset geometry before recording.
            if uses_overlay_scrollbars && fragment.paint.IsPrinting() {
                return;
            }
            let visual_rect = AbsoluteRoundedRect(self.node, axis.track_offset, axis.track_size);
            if !IsVisible(self.node, &visual_rect) {
                return;
            }
            // Source: scrollable_area_painter.cc:340-349. A custom scrollbar
            // paints its LayoutCustomScrollbarParts as drawings
            // (CustomScrollbar::Paint -> ScrollbarTheme::Paint:
            // kScrollbarTrackAndButtons, then kScrollbarThumb, each a
            // DrawingRecorder on the Scrollbar client) instead of a
            // ScrollbarDisplayItem.
            if let Some(parts) = axis.custom_parts.as_deref() {
                let _scrollbar_effect = ScrollbarProperties(self.node, axis.horizontal)
                    .map(|state| ScopedPaintChunkProperties::state(self.context, state));
                let client = DisplayItemClientInfo {
                    is_cacheable: axis.display_item_client_is_cacheable,
                    invalidation_reason: axis.display_item_client_invalidation_reason,
                    is_just_created: axis.display_item_client_is_just_created.get(),
                };
                for (thumb, r#type) in [
                    (false, DisplayItemIdType::kScrollbarTrackAndButtons),
                    (true, DisplayItemIdType::kScrollbarThumb),
                ] {
                    if !parts.iter().any(|part| part.thumb == thumb) {
                        continue;
                    }
                    let id = DisplayItemId {
                        client_id: axis.display_item_client_id,
                        r#type,
                        fragment: self.node.DisplayItemFragment(),
                    };
                    let _recorder = DrawingRecorder::with_client(
                        self.context,
                        self.node,
                        id,
                        client,
                        visual_rect,
                    );
                    // CustomScrollbarTheme::PaintIntoRect (custom_scrollbar_theme.cc:
                    // 207-227): the part's box decoration background in its
                    // border box.
                    for part in parts.iter().filter(|part| part.thumb == thumb) {
                        let rect = AbsoluteRoundedRect(self.node, part.offset, part.size);
                        let corner = |radius: [f64; 2]| PaintCornerRadius {
                            x: radius[0],
                            y: radius[1],
                        };
                        let rounded = part
                            .radii
                            .iter()
                            .any(|radius| radius[0] > 0.0 && radius[1] > 0.0);
                        self.context.borrow_mut().Append(
                            DisplayItem {
                                r#type: if rounded {
                                    DisplayItemType::kDrawRoundedRect
                                } else {
                                    DisplayItemType::kDrawRect
                                },
                                phase: info.phase,
                                node_id: fragment.ViewNodeId(),
                                rect,
                                color: part.background_color,
                                corner_radius: part.radii[0][0],
                                corner_radii: PaintCornerRadii {
                                    top_left: corner(part.radii[0]),
                                    top_right: corner(part.radii[1]),
                                    bottom_right: corner(part.radii[2]),
                                    bottom_left: corner(part.radii[3]),
                                },
                                antialias: rounded,
                                ..Default::default()
                            },
                            self.node,
                        );
                    }
                }
                // TODO(custom-scrollbar): RecordScrollHitTestData(scrollbar,
                // kScrollbarHitTest, ..., kMixed) for main-thread hit testing
                // of custom scrollbars (scrollable_area_painter.cc:342-349).
                return;
            }
            // Consumed from the live Scrollbar when recorded; a detached
            // payload conservatively needs an update of every part.
            let display_update = fragment
                .paint
                .TakeScrollbarNeedsUpdateDisplay(axis.display_item_client_id);
            let needs_update_display = display_update
                .map(|update| update.needs_update_display)
                .or(axis.needs_update_display)
                .unwrap_or(true);
            let thumb_needs_repaint = display_update
                .map_or(needs_update_display, |update| update.thumb_needs_repaint);
            let track_and_buttons_need_repaint = display_update
                .map_or(needs_update_display, |update| update.track_and_buttons_need_repaint);
            let _scrollbar_effect = ScrollbarProperties(self.node, axis.horizontal)
                .map(|state| ScopedPaintChunkProperties::state(self.context, state));
            self.context.borrow_mut().BeginScrollbarDisplayItem(
                DisplayItemId {
                    client_id: axis.display_item_client_id,
                    r#type: if axis.horizontal {
                        DisplayItemIdType::kScrollbarHorizontal
                    } else {
                        DisplayItemIdType::kScrollbarVertical
                    },
                    fragment: self.node.DisplayItemFragment(),
                },
                // Scrollbar::DisplayItemClient, read from the live Scrollbar
                // for this recording.
                DisplayItemClientInfo {
                    is_cacheable: axis.display_item_client_is_cacheable,
                    invalidation_reason: axis.display_item_client_invalidation_reason,
                    is_just_created: axis.display_item_client_is_just_created.get(),
                },
                visual_rect,
                Some(scroll_translation.clone()),
                crate::paint_engine::ScrollbarDisplayItemData {
                    element_id: axis.compositor_element_id,
                    // ScrollbarLayerDelegate::TrackRect / ThumbRect /
                    // Back/ForwardButtonRect: the theme rects offset by
                    // -scrollbar.Location() (scrollbar_layer_delegate.cc:
                    // 89-131).
                    track_rect: PaintRect {
                        x: axis.theme_track_offset.x - axis.track_offset.x,
                        y: axis.theme_track_offset.y - axis.track_offset.y,
                        width: axis.theme_track_size.width,
                        height: axis.theme_track_size.height,
                    },
                    back_button: RelativeToScrollbar(&axis.back_button, axis.track_offset),
                    forward_button: RelativeToScrollbar(&axis.forward_button, axis.track_offset),
                    uses_fluent_scrollbars: theme.uses_fluent_scrollbars,
                    thumb_rect: PaintRect {
                        x: axis.thumb_offset.x - axis.track_offset.x,
                        y: axis.thumb_offset.y - axis.track_offset.y,
                        width: axis.thumb_size.width,
                        height: axis.thumb_size.height,
                    },
                    thumb_color: axis.thumb_color,
                    track_color: axis.track_color,
                    is_opaque: axis.is_opaque,
                    painted_opacity: axis.painted_opacity,
                    painted_thumb_width: axis.painted_thumb_width,
                    rounded_thumb,
                    is_solid_color: theme.is_solid_color,
                    uses_solid_color_thumb: controls.UsesSolidColorThumb(),
                    uses_macos_painted_scrollbars: theme.uses_macos_painted_scrollbars,
                    horizontal: axis.horizontal,
                    overlay: uses_overlay_scrollbars,
                    left_side_vertical: axis.left_side_vertical,
                    minimum_thumb_length: theme.minimum_thumb_length,
                    needs_update_display,
                    thumb_needs_repaint,
                    track_and_buttons_need_repaint,
                    hit_test_opaqueness: ScrollbarHitTestOpaqueness(
                        fragment,
                        !theme.allows_hit_test,
                    ),
                },
                fragment.paint.DisplayItemRasterEffectOutset(),
            );
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawScrollbarTrack,
                    phase: info.phase,
                    node_id: fragment.ViewNodeId(),
                    rect: visual_rect,
                    color: axis.track_color,
                    horizontal: axis.horizontal,
                    ..Default::default()
                },
                self.node,
            );
            if axis.thumb_size.width > 0.0 && axis.thumb_size.height > 0.0 {
                let rect = AbsoluteRoundedRect(self.node, axis.thumb_offset, axis.thumb_size);
                if rounded_thumb {
                    // NativeThemeFluent::PaintScrollbarThumb
                    // (native_theme_fluent.cc:262-282): an anti-aliased
                    // SkRRect::MakeRectXY(rect, 999, 999), whose radii
                    // SkRRect scales down to half the shorter side.
                    let radius = rect.width.min(rect.height) / 2.0;
                    let corner = PaintCornerRadius {
                        x: radius,
                        y: radius,
                    };
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kDrawRoundedRect,
                            phase: info.phase,
                            node_id: fragment.ViewNodeId(),
                            rect,
                            color: axis.thumb_color,
                            corner_radius: radius,
                            corner_radii: PaintCornerRadii {
                                top_left: corner,
                                top_right: corner,
                                bottom_right: corner,
                                bottom_left: corner,
                            },
                            antialias: true,
                            ..Default::default()
                        },
                        self.node,
                    );
                } else {
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kDrawScrollbarThumb,
                            phase: info.phase,
                            node_id: fragment.ViewNodeId(),
                            rect,
                            color: axis.thumb_color,
                            horizontal: axis.horizontal,
                            ..Default::default()
                        },
                        self.node,
                    );
                }
            }
            if axis.has_buttons {
                // ScrollbarThemeAura::PaintButton over BackButtonRect and
                // ForwardButtonRect (scrollbar_theme_aura.cc:158-175,
                // 308-339) -> NativeThemeFluent::PaintArrowButton
                // (native_theme_fluent.cc:154-260): the non-overlay button
                // background is a plain rect, then the arrow.
                let origin = AbsoluteRoundedRect(self.node, Offset::default(), Size::default());
                for (button, at_start) in [(&axis.back_button, true), (&axis.forward_button, false)]
                {
                    if button.size.width <= 0.0 || button.size.height <= 0.0 {
                        continue;
                    }
                    let rect = AbsoluteRoundedRect(self.node, button.offset, button.size);
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kDrawScrollbarButton,
                            phase: info.phase,
                            node_id: fragment.ViewNodeId(),
                            rect,
                            color: button.background,
                            horizontal: axis.horizontal,
                            at_start,
                            ..Default::default()
                        },
                        self.node,
                    );
                    if let Some(glyph) = button.arrow_glyph {
                        // NativeThemeFluent::PaintArrowButton's icon branch
                        // (native_theme_fluent.cc:235-255): drawTextBlob of
                        // the kCodePointMap glyph of the Segoe Fluent Icons
                        // typeface at (bounding_rect.x(),
                        // bounding_rect.bottom()), SkFont size
                        // bounding_rect.width() with kAntiAlias edging, in the
                        // arrow foreground color. The glyph run names the
                        // theme typeface itself, as the DrawTextBlobOp's blob
                        // refs it; Raster draws it through its Skia text path.
                        self.context.borrow_mut().Append(
                            DisplayItem {
                                r#type: DisplayItemType::kDrawGlyphRun,
                                phase: info.phase,
                                node_id: fragment.ViewNodeId(),
                                rect,
                                color: button.foreground,
                                typeface: Some(glyph.typeface.Typeface()),
                                font_size: glyph.size,
                                font_smoothing: foundation::FontSmoothing::kAntialiased,
                                text_blob_origin: Offset {
                                    x: origin.x + glyph.origin.x,
                                    y: origin.y + glyph.origin.y,
                                },
                                glyphs: Arc::new(vec![paint_input_types::PaintGlyph {
                                    id: u32::from(glyph.GlyphId()),
                                    ..Default::default()
                                }]),
                                antialias: true,
                                ..Default::default()
                            },
                            self.node,
                        );
                        continue;
                    }
                    let Some(arrow) = button.arrow else {
                        continue;
                    };
                    // NativeThemeBase::PaintArrow (native_theme_base.cc:
                    // 500-508): drawPath with default (non-anti-aliased)
                    // flags in the arrow foreground color.
                    let point = |p: Offset| Offset {
                        x: origin.x + p.x,
                        y: origin.y + p.y,
                    };
                    let path = [
                        (PaintPathVerb::kMoveTo, point(arrow[0])),
                        (PaintPathVerb::kLineTo, point(arrow[1])),
                        (PaintPathVerb::kLineTo, point(arrow[2])),
                        (PaintPathVerb::kClose, point(arrow[0])),
                    ]
                    .into_iter()
                    .map(|(verb, point)| PaintPathCommand {
                        verb,
                        point,
                        ..PaintPathCommand::default()
                    })
                    .collect();
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kDrawPath,
                            phase: info.phase,
                            node_id: fragment.ViewNodeId(),
                            rect,
                            color: button.foreground,
                            line_style: paint_input_types::layout_input::BorderLineStyle::kSolid,
                            path,
                            antialias: false,
                            ..Default::default()
                        },
                        self.node,
                    );
                }
            }
            self.context.borrow_mut().EndDrawingRecorder();
        };
        if let Some(horizontal) = controls.Scrollbar(true) {
            paint_axis(&horizontal);
        }
        if let Some(vertical) = controls.Scrollbar(false) {
            paint_axis(&vertical);
        }
        let corner = controls.ScrollCornerRect();
        let corner_rect = AbsoluteRoundedRect(self.node, corner.offset, corner.size);
        if corner.size.width > 0.0
            && corner.size.height > 0.0
            && IsVisible(self.node, &corner_rect)
            // Source: scrollable_area_painter.cc:429-432. The ordinary source
            // corner remains transparent behind overlay scrollbars.
            && !uses_overlay_scrollbars
        {
            let (corner_client_id, corner_client) = ScrollCornerClient(&controls);
            let corner_id = DisplayItemId {
                client_id: corner_client_id,
                r#type: DisplayItemIdType::kScrollCorner,
                fragment: self.node.DisplayItemFragment(),
            };
            // Source: scrollbar_theme.cc ScrollbarTheme::PaintScrollCorner
            // returns after DrawingRecorder::UseCachedDrawingIfPossible for
            // a valid corner client (kScrollCorner).
            if !self
                .context
                .borrow_mut()
                .UseCachedDrawingWithClient(corner_id, corner_client, None)
            {
            let _corner_recorder = DrawingRecorder::with_client(
                self.context,
                self.node,
                corner_id,
                corner_client,
                corner_rect,
            );
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawScrollbarCorner,
                    phase: info.phase,
                    node_id: fragment.ViewNodeId(),
                    rect: corner_rect,
                    color: controls.ScrollCornerColor(),
                    ..Default::default()
                },
                self.node,
            );
            }
        }
        self.PaintResizer(info, &controls);
    }

    // Source: core/paint/scrollable_area_painter.cc:43-95,116-216. Custom
    // ::-webkit-resizer pseudo painting remains outside this source payload;
    // the ordinary platform resizer follows the source recorder and path.
    // PaintOverflowControls passes the PaintLayerScrollableArea it already
    // holds (scrollable_area_painter.cc:218-446).
    fn PaintResizer(&self, info: &PaintInfo<'c, 'o>, controls: &OverflowControlsPaintView<'_>) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let resizer = controls.ResizerCornerRect(ResizerHitTestType::kResizerForPointer);
        if resizer.size.width <= 0.0 || resizer.size.height <= 0.0 {
            return;
        }
        let visual_rect = AbsoluteRoundedRect(self.node, resizer.offset, resizer.size);
        if !IsVisible(self.node, &visual_rect) {
            return;
        }
        let (corner_client_id, client) = ScrollCornerClient(controls);
        let id = DisplayItemId {
            client_id: corner_client_id,
            r#type: DisplayItemIdType::kResizer,
            fragment: self.node.DisplayItemFragment(),
        };
        if self
            .context
            .borrow_mut()
            .UseCachedDrawingWithClient(id, client, None)
        {
            return;
        }
        let _recorder =
            DrawingRecorder::with_client(self.context, self.node, id, client, visual_rect);
        let (dark_path, light_path, stroke_width) =
            PlatformResizerPaths(
                visual_rect,
                controls.ScaleFromDIP(),
                controls.ShouldPlaceVerticalScrollbarOnLeft(),
            );
        for (path, color) in [
            (
                dark_path,
                Color {
                    red: 0.0,
                    green: 0.0,
                    blue: 0.0,
                    alpha: 153.0 / 255.0,
                },
            ),
            (
                light_path,
                Color {
                    red: 1.0,
                    green: 1.0,
                    blue: 1.0,
                    alpha: 153.0 / 255.0,
                },
            ),
        ] {
            let color = InvertColorIfNeededForFragment(fragment, color, ElementRole::kBackground);
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kStrokePath,
                    phase: info.phase,
                    node_id: fragment.ViewNodeId(),
                    color,
                    line_style: paint_input_types::layout_input::BorderLineStyle::kSolid,
                    stroke_width,
                    path,
                    ..Default::default()
                },
                self.node,
            );
        }
        if !foundation::RuntimeEnabledFeatures::TextAreaResizerFixedSizeEnabled()
            && controls.NeedsScrollCorner()
        {
            for item in [
                DisplayItem {
                    r#type: DisplayItemType::kSave,
                    phase: info.phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                DisplayItem {
                    r#type: DisplayItemType::kClipRect,
                    phase: info.phase,
                    node_id: fragment.ViewNodeId(),
                    rect: visual_rect,
                    antialias: false,
                    ..Default::default()
                },
                DisplayItem {
                    r#type: DisplayItemType::kStrokeRect,
                    phase: info.phase,
                    node_id: fragment.ViewNodeId(),
                    rect: PaintRect {
                        x: visual_rect.x + 0.5,
                        y: visual_rect.y + 0.5,
                        width: visual_rect.width,
                        height: visual_rect.height,
                    },
                    color: Color {
                        red: 217.0 / 255.0,
                        green: 217.0 / 255.0,
                        blue: 217.0 / 255.0,
                        alpha: 1.0,
                    },
                    stroke_width: 1.0,
                    ..Default::default()
                },
                DisplayItem {
                    r#type: DisplayItemType::kRestore,
                    phase: info.phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
            ] {
                self.context.borrow_mut().Append(item, self.node);
            }
        }
    }

    // Source: core/paint/scrollable_area_painter.h:42-45.
    // Source: core/paint/scrollable_area_painter.cc:97-114.
    pub fn RecordResizerScrollHitTestData(&self) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        // Source: scrollable_area_painter.cc RecordResizerScrollHitTestData
        // returns on !box->CanResize() before reading any control geometry;
        // CanResize requires a `resize` style (LayoutBox::CanResize), and
        // without it ResizerCornerRect is empty.
        if !FragmentStyle(fragment).HasResize() {
            return;
        }
        let Some(controls) = fragment.OverflowControls() else {
            return;
        };
        let resizer = controls.ResizerCornerRect(ResizerHitTestType::kResizerForTouch);
        if resizer.size.width <= 0.0 || resizer.size.height <= 0.0 {
            return;
        }
        let (corner_client_id, corner_client) = ScrollCornerClient(&controls);
        self.context.borrow_mut().RecordResizerScrollHitTestData(
            self.node,
            corner_client_id,
            corner_client,
            AbsoluteRoundedRect(self.node, resizer.offset, resizer.size),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pre_paint_tree_walk::PaintTreeNode;
    use layout::result::FragmentPaintData;

    fn node(is_paint_layer: bool) -> PaintTreeNode<'static> {
        let fragment = FragmentPaintData::default();
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.is_paint_layer = is_paint_layer;
        node
    }

    #[test]
    fn overflow_controls_follow_chromium_paint_phases() {
        let layer = node(true);
        assert!(ShouldPaintOverflowControls(
            crate::paint_object::PaintObject::Fixture(&layer),
            false,
            PaintPhase::kSelfBlockBackgroundOnly,
        ));
        assert!(!ShouldPaintOverflowControls(
            crate::paint_object::PaintObject::Fixture(&layer),
            false,
            PaintPhase::kOverlayOverflowControls,
        ));
        let mut self_painting_layer = node(true);
        self_painting_layer.is_self_painting_layer = true;
        assert!(ShouldPaintOverflowControls(
            crate::paint_object::PaintObject::Fixture(&self_painting_layer),
            true,
            PaintPhase::kOverlayOverflowControls,
        ));

        let non_self_painting_layer = node(true);
        assert!(ShouldPaintOverflowControls(
            crate::paint_object::PaintObject::Fixture(&non_self_painting_layer),
            true,
            PaintPhase::kForeground,
        ));
        assert!(!ShouldPaintOverflowControls(
            crate::paint_object::PaintObject::Fixture(&non_self_painting_layer),
            true,
            PaintPhase::kOverlayOverflowControls,
        ));
        non_self_painting_layer
            .needs_reorder_overlay_overflow_controls
            .set(true);
        assert!(ShouldPaintOverflowControls(
            crate::paint_object::PaintObject::Fixture(&non_self_painting_layer),
            true,
            PaintPhase::kOverlayOverflowControls,
        ));
        assert!(!ShouldPaintOverflowControls(
            crate::paint_object::PaintObject::Fixture(&non_self_painting_layer),
            true,
            PaintPhase::kForeground,
        ));
    }

    #[test]
    fn resizer_touch_rect_rounds_only_the_paint_offset() {
        let mut node = node(true);
        node.paint_offset = Offset { x: 10.6, y: 20.4 };
        assert_eq!(
            AbsoluteRoundedRect(
                crate::paint_object::PaintObject::Fixture(&node),
                Offset { x: 70.0, y: 30.0 },
                Size {
                    width: 30.0,
                    height: 30.0,
                },
            ),
            PaintRect {
                x: 81.0,
                y: 50.0,
                width: 30.0,
                height: 30.0,
            }
        );
    }

    #[test]
    #[ignore = "TODO(LB-fixture): needs a live source style"]
    fn scrollbar_hit_testing_follows_the_theme_and_host_box() {
        let mut fragment = FragmentPaintData::default();
        assert_eq!(
            ScrollbarHitTestOpaqueness(&fragment, false),
            crate::paint_engine::PaintHitTestOpaqueness::Opaque
        );
        assert_eq!(
            ScrollbarHitTestOpaqueness(&fragment, true),
            crate::paint_engine::PaintHitTestOpaqueness::Transparent
        );
        assert_eq!(
            ScrollbarHitTestOpaqueness(&fragment, false),
            crate::paint_engine::PaintHitTestOpaqueness::Transparent
        );
    }

    #[test]
    fn platform_resizer_paths_match_fixed_size_chromium_geometry() {
        let rect = PaintRect {
            x: 85.0,
            y: 45.0,
            width: 15.0,
            height: 15.0,
        };
        let (dark, light, width) = PlatformResizerPaths(rect, 1.0, false);
        let points = |path: &[PaintPathCommand]| {
            path.iter()
                .map(|command| (command.point.x, command.point.y))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            points(&dark),
            vec![(98.0, 51.0), (91.0, 58.0), (98.0, 55.0), (95.0, 58.0)]
        );
        assert_eq!(
            points(&light),
            vec![(98.0, 52.0), (92.0, 58.0), (98.0, 56.0), (96.0, 58.0)]
        );
        assert_eq!(width, 1.0);

        let (scaled_dark, _, scaled_width) = PlatformResizerPaths(
            PaintRect {
                width: 30.0,
                height: 30.0,
                ..rect
            },
            2.0,
            true,
        );
        assert_eq!(
            points(&scaled_dark),
            vec![(89.0, 57.0), (103.0, 71.0), (89.0, 64.0), (96.0, 71.0)]
        );
        assert_eq!(scaled_width, 2.0);
    }
}
