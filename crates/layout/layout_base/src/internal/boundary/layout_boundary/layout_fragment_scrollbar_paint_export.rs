//! Chromium scrollbar paint payload projection.
//!
//! Kept as a distinct fragment owner so scrollbar-heavy layout publication
//! has a direct package-qualified sampling frame.

#![allow(non_snake_case)]

use super::*;
use crate::internal::layout_scrollable_area::ResizerHitTestType;
use crate::internal::scrollbar::Scrollbar;
use crate::internal::scrollbar_orientation::ScrollbarOrientation;
use foundation::scrollbar_part::ScrollbarPart;
use paint_input_types::layout_input_types::{
    ArrowRectF, FluentArrowRect, PathForArrow, ScrollbarArrowGlyphPaint, ScrollbarArrowPart,
    ScrollbarColorOverrides,
};

// Package-boundary projection of the source overflow-control state from
// core/paint/paint_layer_scrollable_area.cc:2141-2184,2283-2308 and the
// scrollbar identities from core/scroll/scrollbar.{h,cc}. The projection is
// consumed by Paint without recreating Blink's in-process LayoutObject graph.
/// Whether the box owns overflow controls (the condition under which
/// `ExportScrollbarPaintData` returns a payload) and, if so, its
/// PaintLayerScrollableArea::ShouldOverflowControlsPaintAsOverlay(). Paint
/// tests this per phase, as Chromium reads the scrollable area directly
/// (box_fragment_painter.cc:739-750,1459-1467); materializing the complete
/// payload (and repositioning the controls) for the test is not source work.
pub(crate) fn LiveScrollbarsPaintAsOverlay(box_fragment: &PhysicalBoxFragment) -> Option<bool> {
    let layout_box = DynamicTo::<LayoutBox>(box_fragment.GetLayoutObject());
    if layout_box.is_null() {
        return None;
    }
    let layout_box = unsafe { &*layout_box };
    let area = layout_box.GetScrollableArea();
    if area.is_null()
        || (!unsafe { &*area }.HasHorizontalScrollbar()
            && !unsafe { &*area }.HasVerticalScrollbar()
            && !layout_box.CanResize())
    {
        return None;
    }
    Some(unsafe { &*area }.ShouldOverflowControlsPaintAsOverlay())
}

/// The LayoutBox and its PaintLayerScrollableArea when the box owns
/// overflow controls (a scrollbar or a resizer): the condition under which
/// ScrollableAreaPainter paints anything (scrollable_area_painter.cc:
/// 218-250). Painters read the scrollable area itself, as Chromium does.
pub(crate) fn LiveOverflowControlsBox(
    box_fragment: &PhysicalBoxFragment,
) -> Option<(&LayoutBox, &crate::internal::layout_scrollable_area::PaintLayerScrollableArea)> {
    let layout_box = unsafe { DynamicTo::<LayoutBox>(box_fragment.GetLayoutObject()).as_ref() }?;
    let area = unsafe { layout_box.GetScrollableArea().as_ref() }?;
    if !area.HasHorizontalScrollbar() && !area.HasVerticalScrollbar() && !layout_box.CanResize() {
        return None;
    }
    Some((layout_box, area))
}

/// The inputs ScrollableAreaPainter::PaintScrollbar reads from one live
/// Scrollbar (scrollable_area_painter.cc:309-379; scrollbar.h FrameRect,
/// DisplayItemClient; ScrollbarTheme thumb geometry), computed when Paint
/// records that scrollbar. `None` when the area has no scrollbar on the axis.
/// The controls were positioned by PrePaint's property update
/// (PaintFragmentCursor::PositionOverflowControlsForPrePaint,
/// paint_property_tree_builder.cc:4172-4175); this only reads them.
pub(crate) fn LiveScrollbarPaintAxis(
    layout_box: &LayoutBox,
    area: &crate::internal::layout_scrollable_area::PaintLayerScrollableArea,
    horizontal: bool,
) -> Option<ScrollbarPaintAxis> {
    let (scrollbar, namespace, orientation) = if horizontal {
        if !area.HasHorizontalScrollbar() {
            return None;
        }
        (
            area.HorizontalScrollbar(),
            foundation::CompositorElementIdNamespace::kHorizontalScrollbar,
            ScrollbarOrientation::kHorizontalScrollbar,
        )
    } else {
        if !area.HasVerticalScrollbar() {
            return None;
        }
        (
            area.VerticalScrollbar(),
            foundation::CompositorElementIdNamespace::kVerticalScrollbar,
            ScrollbarOrientation::kVerticalScrollbar,
        )
    };
    let scrollbar = unsafe { scrollbar.as_ref() }?;
    let frame = scrollbar.FrameRect();
    let client = scrollbar.DisplayItemClient();
    // ScrollbarThemeAura paints every part with
    // scrollbar.GetColorProvider(scrollbar.UsedColorScheme())
    // (scrollbar_theme_aura.cc:268-364). The track is always painted in the
    // normal state (lines 275-277); the thumb with GetStateForPart(kThumbPart)
    // (lines 359-363; classic scrollbars are never in Fluent minimal mode);
    // each button with ButtonPartPaintingParams' state (lines 88-105).
    let colors = area.ScrollbarColors();
    // Every part's extra params carry the scrollbar's `scrollbar-color`
    // (scrollbar_theme_aura.cc:291-293,324-330,371-377).
    let overrides = ScrollbarColorOverridesFor(scrollbar);
    // NativeThemeFluent::PaintScrollbarTrack: the track color or
    // kColorWebNativeControlScrollbarTrack (native_theme_fluent.cc:321-324).
    let track_color = colors.TrackColorWith(&overrides);
    let thumb_color = colors.ThumbColorWith(
        scrollbar.GetStateForPart(ScrollbarPart::kThumbPart),
        false,
        &overrides,
    );
    let back_button_color = colors.ArrowBackgroundColorWith(
        scrollbar.ButtonPaintState(ScrollbarPart::kBackButtonStartPart),
        &overrides,
    );
    let forward_button_color = colors.ArrowBackgroundColorWith(
        scrollbar.ButtonPaintState(ScrollbarPart::kForwardButtonEndPart),
        &overrides,
    );
    let mut axis = ScrollbarPaintAxis {
        compositor_element_id: foundation::CompositorElementIdFromUniqueObjectId(
            layout_box.UniqueId(),
            namespace,
        ),
        display_item_client_id: client.Id() as u64,
        display_item_client_invalidation_reason: Some(client.GetPaintInvalidationReason()),
        // ScrollbarDisplayItem::NeedsUpdateDisplay is live Scrollbar state
        // that its first paint consumes; Paint reads and clears it when it
        // records the item (PaintProperties::TakeScrollbarNeedsUpdateDisplay).
        needs_update_display: None,
        display_item_client_is_cacheable: client.IsCacheable(),
        display_item_client_is_just_created: client.IsJustCreated().into(),
        horizontal,
        left_side_vertical: !horizontal && area.ShouldPlaceVerticalScrollbarOnLeft(),
        painted_opacity: area.ScrollbarPaintedOpacity(orientation),
        painted_thumb_width: area.ScrollbarPaintedThumbWidth(scrollbar),
        track_color,
        thumb_color,
        is_opaque: scrollbar.IsOpaque(),
        back_button_color,
        forward_button_color,
        track_offset: Offset {
            x: frame.x() as f64,
            y: frame.y() as f64,
        },
        track_size: Size {
            width: frame.width().max(0) as f64,
            height: frame.height().max(0) as f64,
        },
        ..ScrollbarPaintAxis::default()
    };
    SetScrollbarThumb(&mut axis, scrollbar);
    axis.custom_parts = CustomScrollbarPartsPaint(scrollbar);
    // ScrollbarThemeOverlay::ThumbRect (scrollbar_theme_overlay.cc:146-159).
    // Keep the track and hit geometry intact. A left-side vertical thumb
    // leaves its margin on the opposite edge.
    if scrollbar.IsOverlayScrollbar() && !scrollbar.IsCustomScrollbar() {
        if let Some(dip) = scrollbar.ThemeMetrics().rounded_overlay_thumb_dip {
            let pixels = (f64::from(dip) * area.ScaleFromDIP()).round().max(1.);
            let size = &mut axis.thumb_size;
            if horizontal {
                size.height = size.height.min(pixels);
            } else {
                if axis.left_side_vertical {
                    axis.thumb_offset.x += (size.width - pixels).max(0.);
                }
                size.width = size.width.min(pixels);
            }
        }
    }
    // ScrollbarThemeAura::PaintButton (scrollbar_theme_aura.cc:308-339)
    // paints each button in ButtonPartPaintingParams' part and state
    // (lines 88-105) through NativeThemeFluent::PaintArrowButton
    // (native_theme_fluent.cc:154-260): the arrow-background rect, then the
    // arrow in GetScrollbarArrowForegroundColor (native_theme_base.cc:467-481).
    let theme = scrollbar.ThemeMetrics();
    for (button, part, arrow_part) in [
        (
            &mut axis.back_button,
            ScrollbarPart::kBackButtonStartPart,
            if horizontal {
                ScrollbarArrowPart::kScrollbarLeftArrow
            } else {
                ScrollbarArrowPart::kScrollbarUpArrow
            },
        ),
        (
            &mut axis.forward_button,
            ScrollbarPart::kForwardButtonEndPart,
            if horizontal {
                ScrollbarArrowPart::kScrollbarRightArrow
            } else {
                ScrollbarArrowPart::kScrollbarDownArrow
            },
        ),
    ] {
        let state = scrollbar.ButtonPaintState(part);
        button.background = colors.ArrowBackgroundColorWith(state, &overrides);
        button.foreground = colors.ArrowForegroundColorWith(button.background, state, &overrides);
        button.arrow = None;
        button.arrow_glyph = None;
        if theme.uses_fluent_scrollbars && button.size.width > 0.0 && button.size.height > 0.0 {
            let rect = FluentArrowRect(
                ArrowRectF {
                    x: button.offset.x as f32,
                    y: button.offset.y as f32,
                    width: button.size.width as f32,
                    height: button.size.height as f32,
                },
                arrow_part,
                state,
                theme.ArrowIconsAvailable(),
            );
            if let Some(typeface) = theme.arrow_icon_typeface {
                // native_theme_fluent.cc:235-255: the kCodePointMap glyph as
                // a text blob at (bounding_rect.x(), bounding_rect.bottom())
                // with SkFont size bounding_rect.width().
                button.arrow_glyph = Some(ScrollbarArrowGlyphPaint {
                    typeface,
                    part: arrow_part,
                    origin: Offset {
                        x: rect.x as f64,
                        y: (rect.y + rect.height) as f64,
                    },
                    size: rect.width as f64,
                });
            } else {
                // native_theme_fluent.cc:256-259: NativeThemeBase::PaintArrow.
                button.arrow = Some(PathForArrow(rect, arrow_part).map(|(x, y)| Offset {
                    x: x as f64,
                    y: y as f64,
                }));
            }
        }
    }
    Some(axis)
}

/// The LayoutCustomScrollbarParts of a custom scrollbar in the order
/// CustomScrollbar::Paint paints them: CustomScrollbarTheme::
/// PaintTrackBackgroundAndButtons (custom_scrollbar_theme.cc:154-186: the
/// scrollbar background, the four buttons, the track background, the two
/// track pieces) under kScrollbarTrackAndButtons, then PaintThumb
/// (custom_scrollbar_theme.cc:195-199) under kScrollbarThumb. Each part's
/// rect is CustomScrollbar::PositionScrollbarParts' (custom_scrollbar.cc:
/// 377-424).
// TODO(custom-scrollbar): CustomScrollbarTheme::PaintIntoRect paints every
// phase of the part (ObjectPainter::PaintAllPhasesAtomically,
// custom_scrollbar_theme.cc:207-227): background images, background-clip,
// borders, box-shadow and outline are not carried yet; only the background
// color in the rounded border box is.
fn CustomScrollbarPartsPaint(scrollbar: &Scrollbar) -> Option<Arc<[crate::boundary_types::CustomScrollbarPartPaint]>> {
    if !scrollbar.IsCustomScrollbar() {
        return None;
    }
    const ORDER: [ScrollbarPart; 9] = [
        ScrollbarPart::kScrollbarBGPart,
        ScrollbarPart::kBackButtonStartPart,
        ScrollbarPart::kBackButtonEndPart,
        ScrollbarPart::kForwardButtonStartPart,
        ScrollbarPart::kForwardButtonEndPart,
        ScrollbarPart::kTrackBGPart,
        ScrollbarPart::kBackTrackPart,
        ScrollbarPart::kForwardTrackPart,
        ScrollbarPart::kThumbPart,
    ];
    let mut parts = Vec::new();
    for part in ORDER {
        let Some(style) = scrollbar.CustomPartStyle(part) else {
            continue;
        };
        let Some(rect) = scrollbar.CustomPartRect(part) else {
            continue;
        };
        // CustomScrollbarTheme::HasThumb / SplitTrack: an empty thumb or
        // track piece paints nothing; neither does a hidden part
        // (BoxFragmentPainter skips a non-visible box's decorations).
        if rect.IsEmpty() || style.Visibility() != style_values::EVisibility::kVisible {
            continue;
        }
        let width = rect.width() as f32;
        let height = rect.height() as f32;
        let radius = |size: &foundation::LengthSize| {
            [
                foundation::FloatValueForLength(size.Width(), width).max(0.0) as f64,
                foundation::FloatValueForLength(size.Height(), height).max(0.0) as f64,
            ]
        };
        let mut radii = [
            radius(style.BorderTopLeftRadius()),
            radius(style.BorderTopRightRadius()),
            radius(style.BorderBottomRightRadius()),
            radius(style.BorderBottomLeftRadius()),
        ];
        // FloatRoundedRect::ConstrainRadii (float_rounded_rect.cc): scale
        // every radius by the smallest side / sum-of-radii factor.
        let (w, h) = (width as f64, height as f64);
        let factor = [
            (w, radii[0][0] + radii[1][0]),
            (h, radii[1][1] + radii[2][1]),
            (w, radii[2][0] + radii[3][0]),
            (h, radii[3][1] + radii[0][1]),
        ]
        .into_iter()
        .filter(|&(_, sum)| sum > 0.0)
        .map(|(side, sum)| side / sum)
        .fold(1.0f64, f64::min);
        if factor < 1.0 {
            for corner in &mut radii {
                corner[0] *= factor;
                corner[1] *= factor;
            }
        }
        parts.push(crate::boundary_types::CustomScrollbarPartPaint {
            thumb: part == ScrollbarPart::kThumbPart,
            offset: Offset {
                x: rect.x() as f64,
                y: rect.y() as f64,
            },
            size: Size {
                width: w,
                height: h,
            },
            background_color: layout_style_paint::style_paint_values::ColorValue(
                layout_style_paint::visited_dependent_color::VisitedDependentColorFast(
                    style,
                    layout_style_paint::visited_dependent_color::ColorLonghand::kBackgroundColor,
                ),
            ),
            radii,
        });
    }
    Some(parts.into())
}

/// The `scrollbar-color` extra params of one scrollbar's parts
/// (ScrollbarThemeAura, scrollbar_theme_aura.cc:291-293,324-330,371-377).
fn ScrollbarColorOverridesFor(scrollbar: &Scrollbar) -> ScrollbarColorOverrides {
    ScrollbarColorOverrides::new(
        scrollbar
            .ScrollbarThumbColor()
            .map(layout_style_paint::style_paint_values::ColorValue),
        scrollbar
            .ScrollbarTrackColor()
            .map(layout_style_paint::style_paint_values::ColorValue),
        scrollbar.ThemeMetrics().uses_fluent_scrollbars,
    )
}

#[inline(never)]
pub(crate) fn ExportScrollbarPaintData(
    box_fragment: &PhysicalBoxFragment,
) -> Option<Arc<ScrollbarPaintData>> {
    let (layout_box, area) = LiveOverflowControlsBox(box_fragment)?;
    let theme = layout_box.ScrollbarThemeForLayout();
    let uses_overlay_scrollbars = area.HasOverlayScrollbars();
    let should_paint_as_overlay = area.ShouldOverflowControlsPaintAsOverlay();
    let vertical_on_left = area.ShouldPlaceVerticalScrollbarOnLeft();

    let corner_client = area.ScrollCornerDisplayItemClient();
    // ScrollableAreaPainter::PaintScrollCorner hands the theme the vertical
    // scrollbar, else the horizontal one, whose track color the corner uses
    // (scrollbar_theme_aura.cc PaintScrollCorner; native_theme_fluent.cc:
    // 327-337).
    let corner_overrides = unsafe { area.VerticalScrollbar().as_ref() }
        .or_else(|| unsafe { area.HorizontalScrollbar().as_ref() })
        .map(ScrollbarColorOverridesFor)
        .unwrap_or_default();
    let colors = area.ScrollbarColors();
    let mut data = ScrollbarPaintData {
        corner_client_invalidation_reason: corner_client
            .map(|client| client.GetPaintInvalidationReason()),
        corner_client_id: corner_client.map_or(0, |client| client.Id() as u64),
        corner_client_is_cacheable: corner_client.is_some_and(|client| client.IsCacheable()),
        corner_client_is_just_created: corner_client
            .is_some_and(|client| client.IsJustCreated())
            .into(),
        should_paint_as_overlay,
        uses_overlay_scrollbars,
        is_solid_color: theme.is_solid_color,
        uses_macos_painted_scrollbars: theme.uses_macos_painted_scrollbars,
        theme_disallows_hit_test: !theme.allows_hit_test,
        minimum_thumb_length: theme.minimum_thumb_length,
        resizer_on_left: vertical_on_left,
        resizer_paint_scale: area.ScaleFromDIP(),
        needs_scroll_corner: area.NeedsScrollCorner(),
        // The area's ColorProvider colors in the normal state; each axis
        // carries its own per-part state colors.
        track_color: colors.TrackColorWith(&corner_overrides),
        thumb_color: colors.ThumbColorWith(Default::default(), false, &corner_overrides),
        button_color: colors.TrackColorWith(&corner_overrides),
        // NativeThemeFluent::PaintScrollbarCorner: the track color or
        // kColorWebNativeControlScrollbarCorner (native_theme_fluent.cc:327-337).
        corner_color: colors.CornerColorWith(&corner_overrides),
        ..ScrollbarPaintData::default()
    };
    let corner_rect = area.ScrollCornerRect();
    let resizer_pointer_rect = area.ResizerCornerRect(ResizerHitTestType::kResizerForPointer);
    let resizer_touch_rect = area.ResizerCornerRect(ResizerHitTestType::kResizerForTouch);

    data.horizontal = LiveScrollbarPaintAxis(layout_box, area, true);
    data.vertical = LiveScrollbarPaintAxis(layout_box, area, false);
    if !corner_rect.IsEmpty() {
        data.corner_offset = Offset {
            x: corner_rect.x() as f64,
            y: corner_rect.y() as f64,
        };
        data.corner_size = Size {
            width: corner_rect.width() as f64,
            height: corner_rect.height() as f64,
        };
    }
    if !resizer_touch_rect.IsEmpty() {
        data.resizer_touch_offset = Offset {
            x: resizer_touch_rect.x() as f64,
            y: resizer_touch_rect.y() as f64,
        };
        data.resizer_touch_size = Size {
            width: resizer_touch_rect.width() as f64,
            height: resizer_touch_rect.height() as f64,
        };
    }
    if !resizer_pointer_rect.IsEmpty() {
        data.resizer_pointer_offset = Offset {
            x: resizer_pointer_rect.x() as f64,
            y: resizer_pointer_rect.y() as f64,
        };
        data.resizer_pointer_size = Size {
            width: resizer_pointer_rect.width() as f64,
            height: resizer_pointer_rect.height() as f64,
        };
    }
    Some(Arc::new(data))
}

/// The DisplayItemClient facts of a live client, as PaintController reads
/// them (display_item_client.h:60-80).
pub(crate) fn LiveClientFacts(client: &DisplayItemClient) -> (u64, crate::fragment_tree::PaintClientState) {
    (
        client.Id() as u64,
        crate::fragment_tree::PaintClientState {
            invalidation_reason: Some(client.GetPaintInvalidationReason()),
            is_cacheable: client.IsCacheable(),
            is_just_created: client.IsJustCreated(),
        },
    )
}

/// The overflow-control DisplayItemClients of the box (scroll corner and
/// scrollbars), under the same condition as `ExportScrollbarPaintData`.
/// PrePaint's client directory and just-created checks read these clients
/// directly from PaintLayerScrollableArea (paint_layer_scrollable_area.h
/// ScrollCornerDisplayItemClient, Scrollbar::DisplayItemClient), not from a
/// positioned paint payload.
pub(crate) fn LiveScrollbarClients(
    box_fragment: &PhysicalBoxFragment,
) -> Option<crate::fragment_tree::ScrollbarClients> {
    let layout_box = DynamicTo::<LayoutBox>(box_fragment.GetLayoutObject());
    if layout_box.is_null() {
        return None;
    }
    let layout_box = unsafe { &*layout_box };
    let area = layout_box.GetScrollableArea();
    if area.is_null()
        || (!unsafe { &*area }.HasHorizontalScrollbar()
            && !unsafe { &*area }.HasVerticalScrollbar()
            && !layout_box.CanResize())
    {
        return None;
    }
    let area = unsafe { &*area };
    Some(crate::fragment_tree::ScrollbarClients {
        corner: area.ScrollCornerDisplayItemClient().map(LiveClientFacts),
        horizontal: unsafe { area.HorizontalScrollbar().as_ref() }
            .map(|scrollbar| LiveClientFacts(scrollbar.DisplayItemClient())),
        vertical: unsafe { area.VerticalScrollbar().as_ref() }
            .map(|scrollbar| LiveClientFacts(scrollbar.DisplayItemClient())),
    })
}

/// PaintLayerScrollableArea::GetScrollingBackgroundDisplayItemClient() of a
/// box that `LiveScrollContainer` reports, without its scroll geometry.
pub(crate) fn LiveScrollingBackgroundClient(
    box_fragment: &PhysicalBoxFragment,
) -> Option<(u64, crate::fragment_tree::PaintClientState)> {
    let layout_box = LiveScrollContainerBox(box_fragment)?;
    let area = layout_box.GetScrollableArea();
    assert!(!area.is_null());
    Some(LiveClientFacts(
        unsafe { &*area }.GetScrollingBackgroundDisplayItemClient(),
    ))
}
