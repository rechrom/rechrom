#![allow(non_snake_case)]

// Painter family: box. Names only its own family's modules, the
// painter base, paint_artifact, prepaint, layout and value roots; other
// families are reached through the PainterRegistry.

use std::cell::RefCell;

use layout::result::GapRuleSide;
use layout::values::{BackgroundBleedAvoidance, BleedAvoidanceIsClipping};
use paint_input_types::layout_input::{
    BorderLineStyle, Edges, Offset, PaintPathCommand, PaintPathVerb, Size,
};
use paint_input_types::layout_input_types::Color;
use paint_input_types::paint_input::PaintCornerRadii;
use paint_artifact::cc::paint::path_effect::PathEffect;
use paint_artifact::styled_stroke_data::{GeometryInfo, StrokeStyle, StyledStrokeData};

use crate::contoured_border_geometry::{ConicRoundedRectPath, ResolveCornerRadiiForStyle, RoundedRectPath};
use crate::fragment_style::{FragmentStyle, InvertColorIfNeededForFragment, StyleBorderColors};
use crate::paint_auto_dark_mode::ElementRole;
use crate::paint_context::PaintContext;
use crate::paint_engine::{DisplayItem, DisplayItemType, PaintPhase};
use crate::paint_object::PaintObject;
use crate::PaintRect;

// cpp: paint/box_border_painter.h:25-182
pub struct BoxBorderPainter<'n, 'f, 'c, 'o> {
    node: PaintObject<'n, 'f>,
    context: &'c RefCell<PaintContext<'o>>,
    border_rect: PaintRect,
}

/// Chromium BoxBorderPainter::DrawBoxSide for an already pixel-snapped gap
/// decoration strip. Gap rules have no adjacent border widths, so the source
/// recursion reduces to axis-aligned fills and styled center lines.
// cpp: paint/box_border_painter.cc:570-610,612-843,921-979,2497-2509
pub fn DrawBoxSide(
    node: PaintObject<'_, '_>,
    context: &RefCell<PaintContext<'_>>,
    phase: PaintPhase,
    rect: PaintRect,
    side: GapRuleSide,
    color: Color,
    style: BorderLineStyle,
) {
    if matches!(style, BorderLineStyle::kNone | BorderLineStyle::kHidden) {
        return;
    }
    let edge = match side {
        GapRuleSide::Top => 0,
        GapRuleSide::Right => 1,
        GapRuleSide::Bottom => 2,
        GapRuleSide::Left => 3,
    };
    let horizontal = matches!(side, GapRuleSide::Top | GapRuleSide::Bottom);
    let thickness = if horizontal { rect.height } else { rect.width };
    let length = if horizontal { rect.width } else { rect.height };
    let thickness_px = thickness as i32;
    if thickness_px <= 0 || length <= 0.0 {
        return;
    }
    let style = if (style == BorderLineStyle::kDouble && thickness_px < 3)
        || (matches!(style, BorderLineStyle::kRidge | BorderLineStyle::kGroove)
            && thickness_px <= 1)
    {
        BorderLineStyle::kSolid
    } else {
        style
    };
    let fragment = node
        .Fragment()
        .expect("box side owner has a fragment");
    let styled_color = |line_style| {
        InvertColorIfNeededForFragment(
            fragment,
            StyledBorderColor(edge, line_style, color, false),
            ElementRole::kBackground,
        )
    };
    let append_rect = |draw_rect: PaintRect, draw_color: Color| {
        context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kDrawRect,
                phase,
                node_id: fragment.ViewNodeId(),
                rect: draw_rect,
                color: draw_color,
                line_style: BorderLineStyle::kSolid,
                ..Default::default()
            },
            node,
        );
    };

    match style {
        BorderLineStyle::kDotted | BorderLineStyle::kDashed => {
            DrawDashedOrDottedBoxSide(
                node,
                context,
                phase,
                rect,
                horizontal,
                styled_color(style),
                thickness_px,
                length,
                style,
            );
        }
        BorderLineStyle::kDouble => {
            let band = f64::from((thickness_px + 1) / 3);
            let bands = if horizontal {
                [
                    PaintRect {
                        height: band,
                        ..rect
                    },
                    PaintRect {
                        y: rect.y + rect.height - band,
                        height: band,
                        ..rect
                    },
                ]
            } else {
                [
                    PaintRect {
                        width: band,
                        ..rect
                    },
                    PaintRect {
                        x: rect.x + rect.width - band,
                        width: band,
                        ..rect
                    },
                ]
            };
            let color = styled_color(BorderLineStyle::kSolid);
            for band in bands {
                append_rect(band, color);
            }
        }
        BorderLineStyle::kGroove | BorderLineStyle::kRidge => {
            let (outer, inner) = SplitBorderEdgeRect(rect, edge);
            let outer_style = if style == BorderLineStyle::kGroove {
                BorderLineStyle::kInset
            } else {
                BorderLineStyle::kOutset
            };
            let inner_style = if style == BorderLineStyle::kGroove {
                BorderLineStyle::kOutset
            } else {
                BorderLineStyle::kInset
            };
            append_rect(outer, styled_color(outer_style));
            append_rect(inner, styled_color(inner_style));
        }
        BorderLineStyle::kInset | BorderLineStyle::kOutset | BorderLineStyle::kSolid => {
            append_rect(rect, styled_color(style));
        }
        BorderLineStyle::kNone | BorderLineStyle::kHidden => unreachable!(),
    }
}

/// DrawDashedOrDottedBoxSide -> DrawLineWithStyle for one pixel-snapped
/// side rect: the stroke runs along the side's center line with
/// StyledStrokeData's dash effect; thin dotted sides (StrokeIsDashed) get
/// their endpoint dots enforced as rects (EnforceDotsAtEndpoints), thick
/// dotted sides are zero-length round-capped dashes inset by half a width.
// cpp: paint/box_border_painter.cc:405-499 (EnforceDotsAtEndpoints),
// 501-559 (DrawLineWithStyle), 562-598 (DrawDashedOrDottedBoxSide)
#[allow(clippy::too_many_arguments)]
fn DrawDashedOrDottedBoxSide(
    node: PaintObject<'_, '_>,
    context: &RefCell<PaintContext<'_>>,
    phase: PaintPhase,
    rect: PaintRect,
    horizontal: bool,
    draw_color: Color,
    thickness_px: i32,
    length: f64,
    style: BorderLineStyle,
) {
    let fragment = node
        .Fragment()
        .expect("box side owner has a fragment");
    let append_rect = |draw_rect: PaintRect, draw_color: Color| {
        context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kDrawRect,
                phase,
                node_id: fragment.ViewNodeId(),
                rect: draw_rect,
                color: draw_color,
                line_style: BorderLineStyle::kSolid,
                ..Default::default()
            },
            node,
        );
    };
    let half = f64::from(thickness_px / 2);
    let mut p1 = if horizontal {
        (rect.x, rect.y + half)
    } else {
        (rect.x + half, rect.y)
    };
    let mut p2 = if horizontal {
        (rect.x + rect.width, p1.1)
    } else {
        (p1.0, rect.y + rect.height)
    };
    let stroke_style = if style == BorderLineStyle::kDashed {
        StrokeStyle::kDashedStroke
    } else {
        StrokeStyle::kDottedStroke
    };
    let mut styled_stroke = StyledStrokeData::default();
    styled_stroke.SetThickness(thickness_px as f32);
    styled_stroke.SetStyle(stroke_style);
    let stroke_data = styled_stroke.ConvertToStrokeData(&GeometryInfo {
        path_length: length as i32,
        dash_thickness: thickness_px,
        closed_path: false,
    });

    if style == BorderLineStyle::kDotted
        && StyledStrokeData::StrokeIsDashed(thickness_px as f32, stroke_style)
    {
        let mod_4 = (length as i32) % 4;
        let mod_6 = (length as i32) % 6;
        let mut use_start_dot = false;
        let mut start_dot_growth = 0;
        let mut start_line_offset = 0;
        let mut use_end_dot = false;
        let mut end_dot_growth = 0;
        if (thickness_px == 1 && (length as i32) % 2 == 0)
            || (thickness_px == 3 && mod_6 == 0)
        {
            use_start_dot = true;
            start_dot_growth = 1;
            start_line_offset = 1;
        }
        if (thickness_px == 2 && (mod_4 == 0 || mod_4 == 1))
            || (thickness_px == 3 && (mod_6 == 1 || mod_6 == 2))
        {
            use_start_dot = true;
            start_line_offset = -1;
        }
        if (thickness_px == 2 && mod_4 == 0) || (thickness_px == 3 && mod_6 == 1) {
            use_end_dot = true;
        }
        if (thickness_px == 2 && mod_4 == 3)
            || (thickness_px == 3 && (mod_6 == 4 || mod_6 == 5))
        {
            use_start_dot = true;
            start_line_offset = 1;
        }
        if thickness_px == 3 && mod_6 == 5 {
            use_end_dot = true;
        } else if thickness_px == 3 && mod_6 == 0 {
            use_end_dot = true;
            end_dot_growth = 1;
        }
        if use_start_dot {
            let dot = if horizontal {
                PaintRect {
                    x: p1.0,
                    y: p1.1 - half,
                    width: f64::from(thickness_px + start_dot_growth),
                    height: f64::from(thickness_px),
                }
            } else {
                PaintRect {
                    x: p1.0 - half,
                    y: p1.1,
                    width: f64::from(thickness_px),
                    height: f64::from(thickness_px + start_dot_growth),
                }
            };
            append_rect(dot, draw_color);
            if horizontal {
                p1.0 += f64::from(2 * thickness_px + start_line_offset);
            } else {
                p1.1 += f64::from(2 * thickness_px + start_line_offset);
            }
        }
        if use_end_dot {
            let dot = if horizontal {
                PaintRect {
                    x: p2.0 - f64::from(thickness_px + end_dot_growth),
                    y: p2.1 - half,
                    width: f64::from(thickness_px + end_dot_growth),
                    height: f64::from(thickness_px),
                }
            } else {
                PaintRect {
                    x: p2.0 - half,
                    y: p2.1 - f64::from(thickness_px + end_dot_growth),
                    width: f64::from(thickness_px),
                    height: f64::from(thickness_px + end_dot_growth),
                }
            };
            append_rect(dot, draw_color);
            if horizontal {
                p2.0 -= f64::from(thickness_px + end_dot_growth + 1);
            } else {
                p2.1 -= f64::from(thickness_px + end_dot_growth + 1);
            }
        }
    } else if style == BorderLineStyle::kDotted {
        let endpoint_inset = f64::from(thickness_px) / 2.0;
        if horizontal {
            p1.0 += endpoint_inset;
            p2.0 -= endpoint_inset;
        } else {
            p1.1 += endpoint_inset;
            p2.1 -= endpoint_inset;
        }
    }
    if thickness_px % 2 != 0 {
        if horizontal {
            p1.1 += 0.5;
            p2.1 += 0.5;
        } else {
            p1.0 += 0.5;
            p2.0 += 0.5;
        }
    }
    let mut item = DisplayItem {
        r#type: DisplayItemType::kStrokeLine,
        phase,
        node_id: fragment.ViewNodeId(),
        rect: PaintRect {
            x: p1.0,
            y: p1.1,
            width: p2.0 - p1.0,
            height: p2.1 - p1.1,
        },
        color: draw_color,
        line_style: style,
        stroke_width: f64::from(thickness_px),
        antialias: true,
        ..Default::default()
    };
    if let Some(effect) = stroke_data.DashEffect() {
        let PathEffect::Dash { intervals, phase } = effect.as_ref() else {
            unreachable!("StyledStrokeData only resolves dash path effects")
        };
        item.dash_intervals = intervals.iter().copied().map(f64::from).collect();
        item.dash_offset = f64::from(*phase);
    }
    item.round_cap = style == BorderLineStyle::kDotted
        && !StyledStrokeData::StrokeIsDashed(thickness_px as f32, stroke_style);
    context.borrow_mut().Append(item, node);
}

impl<'n, 'f, 'c, 'o> BoxBorderPainter<'n, 'f, 'c, 'o> {
    // cpp: paint/box_border_painter.h:28-33
    pub fn new(
        node: PaintObject<'n, 'f>,
        context: &'c RefCell<PaintContext<'o>>,
        border_rect: PaintRect,
    ) -> Self {
        Self {
            node,
            context,
            border_rect,
        }
    }

    // cpp: paint/box_border_painter.h:25-31
    // cpp: paint/box_border_painter.cc:1336-1494
    pub fn PaintBorder(&self, phase: PaintPhase, bleed_avoidance: BackgroundBleedAvoidance) {
        self.Paint(phase, bleed_avoidance, false);
    }

    // cpp: paint/box_border_painter.h:34-44
    // cpp: paint/box_border_painter.cc:1374-1494
    pub fn PaintBorderArea(&self, phase: PaintPhase) {
        self.Paint(phase, BackgroundBleedAvoidance::kBackgroundBleedNone, true);
    }

    // cpp: paint/box_border_painter.cc:37-2518
    fn Paint(
        &self,
        phase: PaintPhase,
        bleed_avoidance: BackgroundBleedAvoidance,
        alpha_mask: bool,
    ) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let style = &fragment.paint;
        // ComputedStyle::GetBorderEdgeInfo reads each edge's
        // VisitedDependentColor from the painted fragment's style
        // (box_border_painter.cc:1336-1494; computed_style.cc).
        let computed_style = FragmentStyle(fragment);
        let border_colors = StyleBorderColors(computed_style);
        let opaque_mask_color = Color {
            red: 0.0,
            green: 0.0,
            blue: 0.0,
            alpha: 1.0,
        };
        let raw_border_color = |edge: usize| {
            if alpha_mask {
                opaque_mask_color
            } else {
                border_colors[edge]
            }
        };
        let auto_dark_color = |color: Color| {
            if alpha_mask {
                color
            } else {
                InvertColorIfNeededForFragment(fragment, color, ElementRole::kBorder)
            }
        };
        let border_color = |edge: usize| auto_dark_color(raw_border_color(edge));
        let styled_border_color = |edge: usize, line_style: BorderLineStyle| {
            auto_dark_color(StyledBorderColor(
                edge,
                line_style,
                raw_border_color(edge),
                alpha_mask,
            ))
        };
        let border_has_alpha =
            |edge: usize| alpha_mask || border_colors[edge].alpha > 0.0;
        let sides = &fragment.BorderSides();
        let widths = [
            if sides.top { fragment.Borders().top } else { 0.0 },
            if sides.right { fragment.Borders().right } else { 0.0 },
            if sides.bottom {
                fragment.Borders().bottom
            } else {
                0.0
            },
            if sides.left { fragment.Borders().left } else { 0.0 },
        ];
        let decoration = self.node.PixelSnappedRect(&self.border_rect);
        let x = decoration.x;
        let y = decoration.y;
        let width = decoration.width;
        let height = decoration.height;
        let size = Size { width, height };
        let outer_radii = ResolveCornerRadiiForStyle(computed_style, sides, size, Edges::default());
        let first_style = style.BorderStyles()[0];
        let same_colors = alpha_mask
            || (border_colors[0] == border_colors[1]
                && border_colors[0] == border_colors[2]
                && border_colors[0] == border_colors[3]);
        let uniform_rounded_double = sides.HasAllSides()
            && outer_radii.HasRadius()
            && widths[0] >= 3.0
            && first_style == BorderLineStyle::kDouble
            && widths[1] == widths[0]
            && widths[2] == widths[0]
            && widths[3] == widths[0]
            && style.BorderStyles()[1] == first_style
            && style.BorderStyles()[2] == first_style
            && style.BorderStyles()[3] == first_style
            && same_colors
            && border_has_alpha(0);
        if uniform_rounded_double {
            let band = widths[0] / 3.0;
            let inset_rect = |inset: f64| PaintRect {
                x: x + inset,
                y: y + inset,
                width: (width - 2.0 * inset).max(0.0),
                height: (height - 2.0 * inset).max(0.0),
            };
            let radii_at = |inset: f64| {
                ResolveCornerRadiiForStyle(
                    computed_style,
                    sides,
                    size,
                    Edges {
                        top: inset,
                        right: inset,
                        bottom: inset,
                        left: inset,
                    },
                )
            };
            if IsVisible(
                self.node,
                &PaintRect {
                    x,
                    y,
                    width,
                    height,
                },
            ) {
                for (outer_inset, inner_inset) in [(0.0, band), (2.0 * band, widths[0])] {
                    let band_outer_radii = radii_at(outer_inset);
                    let band_inner_radii = radii_at(inner_inset);
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kDrawDoubleRoundedRect,
                            phase,
                            node_id: fragment.ViewNodeId(),
                            rect: inset_rect(outer_inset),
                            inner_rect: inset_rect(inner_inset),
                            color: border_color(0),
                            line_style: BorderLineStyle::kDouble,
                            corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                                &band_outer_radii,
                            ),
                            inner_corner_radius:
                                crate::contoured_border_geometry::UniformCornerRadius(
                                    &band_inner_radii,
                                ),
                            corner_radii: band_outer_radii,
                            inner_corner_radii: band_inner_radii,
                            ..Default::default()
                        },
                        self.node,
                    );
                }
            }
            return;
        }
        let uniform_rounded_dash = sides.HasAllSides()
            && outer_radii.HasRadius()
            && widths[0] > 0.0
            && matches!(
                first_style,
                BorderLineStyle::kDashed | BorderLineStyle::kDotted
            )
            && widths[1] == widths[0]
            && widths[2] == widths[0]
            && widths[3] == widths[0]
            && style.BorderStyles()[1] == first_style
            && style.BorderStyles()[2] == first_style
            && style.BorderStyles()[3] == first_style
            && same_colors
            && border_has_alpha(0);
        if uniform_rounded_dash {
            let half_width = widths[0] * 0.5;
            let centerline = PaintRect {
                x: x + half_width,
                y: y + half_width,
                width: (width - widths[0]).max(0.0),
                height: (height - widths[0]).max(0.0),
            };
            let center_radii = ResolveCornerRadiiForStyle(
                computed_style,
                sides,
                size,
                Edges {
                    top: half_width,
                    right: half_width,
                    bottom: half_width,
                    left: half_width,
                },
            );
            if IsVisible(
                self.node,
                &PaintRect {
                    x,
                    y,
                    width,
                    height,
                },
            ) {
                let mut item = DisplayItem {
                    r#type: DisplayItemType::kStrokePath,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect: PaintRect {
                        x,
                        y,
                        width,
                        height,
                    },
                    color: border_color(0),
                    line_style: first_style,
                    stroke_width: widths[0],
                    corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                        &center_radii,
                    ),
                    corner_radii: center_radii,
                    ..Default::default()
                };
                item.path = RoundedRectPath(&centerline, &center_radii);
                if first_style == BorderLineStyle::kDashed {
                    item.dash_intervals = vec![3.0 * widths[0], 3.0 * widths[0]];
                } else {
                    item.dash_intervals = vec![0.0, 2.0 * widths[0]];
                    item.round_cap = true;
                }
                self.context.borrow_mut().Append(item, self.node);
            }
            return;
        }
        let solid_rounded_ring = sides.HasAllSides()
            && outer_radii.HasRadius()
            && style
                .BorderStyles()
                .iter()
                .all(|line| *line == BorderLineStyle::kSolid)
            && same_colors
            && border_has_alpha(0)
            && widths.iter().any(|width| *width > 0.0);
        if solid_rounded_ring {
            let outer = PaintRect {
                x,
                y,
                width,
                height,
            };
            let inner = PaintRect {
                x: x + widths[3],
                y: y + widths[0],
                width: (width - widths[1] - widths[3]).max(0.0),
                height: (height - widths[0] - widths[2]).max(0.0),
            };
            let inner_radii = ResolveCornerRadiiForStyle(
                computed_style,
                sides,
                size,
                Edges {
                    top: widths[0],
                    right: widths[1],
                    bottom: widths[2],
                    left: widths[3],
                },
            );
            if IsVisible(self.node, &outer) {
                if BleedAvoidanceIsClipping(bleed_avoidance) {
                    let mut item = DisplayItem {
                        r#type: DisplayItemType::kDrawPath,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        rect: inner,
                        color: border_color(0),
                        line_style: BorderLineStyle::kSolid,
                        corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                            &inner_radii,
                        ),
                        corner_radii: inner_radii,
                        inverse_winding: true,
                        ..Default::default()
                    };
                    item.path = ConicRoundedRectPath(&inner, &inner_radii);
                    self.context.borrow_mut().Append(item, self.node);
                    return;
                }
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kDrawDoubleRoundedRect,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        rect: outer,
                        inner_rect: inner,
                        color: border_color(0),
                        line_style: BorderLineStyle::kSolid,
                        corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                            &outer_radii,
                        ),
                        inner_corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                            &inner_radii,
                        ),
                        corner_radii: outer_radii,
                        inner_corner_radii: inner_radii,
                        ..Default::default()
                    },
                    self.node,
                );
            }
            return;
        }
        let mut rounded_solid_edges = outer_radii.HasRadius();
        for (edge, width) in widths.iter().enumerate() {
            if *width > 0.0 && style.BorderStyles()[edge] != BorderLineStyle::kSolid {
                rounded_solid_edges = false;
            }
        }
        if rounded_solid_edges {
            let outer = PaintRect {
                x,
                y,
                width,
                height,
            };
            let inner = PaintRect {
                x: x + widths[3],
                y: y + widths[0],
                width: (width - widths[1] - widths[3]).max(0.0),
                height: (height - widths[0] - widths[2]).max(0.0),
            };
            let inner_radii = ResolveCornerRadiiForStyle(
                computed_style,
                sides,
                size,
                Edges {
                    top: widths[0],
                    right: widths[1],
                    bottom: widths[2],
                    left: widths[3],
                },
            );
            const ADJACENT_EDGES: [[usize; 2]; 4] = [[3, 1], [0, 2], [1, 3], [2, 0]];
            if IsVisible(self.node, &outer) {
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kSave,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        ..Default::default()
                    },
                    self.node,
                );
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kClipRoundedRect,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        rect: outer,
                        corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                            &outer_radii,
                        ),
                        corner_radii: outer_radii,
                        ..Default::default()
                    },
                    self.node,
                );
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kClipOutRoundedRect,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        rect: inner,
                        corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                            &inner_radii,
                        ),
                        corner_radii: inner_radii,
                        ..Default::default()
                    },
                    self.node,
                );
                for (edge, width) in widths.iter().enumerate() {
                    if *width <= 0.0 || !border_has_alpha(edge) {
                        continue;
                    }
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kSave,
                            phase,
                            node_id: fragment.ViewNodeId(),
                            ..Default::default()
                        },
                        self.node,
                    );
                    let corner_clips = BorderEdgeCornerClips(edge, &outer, &inner, &outer_radii);
                    let adjacent_renders = |adjacent: usize| {
                        widths[adjacent] > 0.0
                            && !matches!(
                                style.BorderStyles()[adjacent],
                                BorderLineStyle::kNone | BorderLineStyle::kHidden
                            )
                            && border_has_alpha(adjacent)
                    };
                    let first_adjacent = ADJACENT_EDGES[edge][0];
                    let second_adjacent = ADJACENT_EDGES[edge][1];
                    let first_renders = adjacent_renders(first_adjacent);
                    let second_renders = adjacent_renders(second_adjacent);
                    let mut first_antialias =
                        !first_renders || border_color(edge) != border_color(first_adjacent);
                    let mut second_antialias =
                        !second_renders || border_color(edge) != border_color(second_adjacent);

                    // Chromium treats a missing adjacent edge as completed:
                    // there is no visible seam to antialias or miter against.
                    // Keep the real seam's AA mode here; CombinedBorderEdgeClip
                    // also extends the missing seam to the inner boundary.
                    match (first_renders, second_renders) {
                        (false, true) => first_antialias = second_antialias,
                        (true, false) => second_antialias = first_antialias,
                        _ => {}
                    }
                    if first_antialias == second_antialias {
                        self.context.borrow_mut().Append(
                            BorderEdgeClip(
                                fragment.ViewNodeId(),
                                phase,
                                &CombinedBorderEdgeClip(
                                    edge,
                                    &outer,
                                    &inner,
                                    &corner_clips,
                                    first_renders,
                                    second_renders,
                                ),
                                first_antialias,
                            ),
                            self.node,
                        );
                    } else {
                        self.context.borrow_mut().Append(
                            BorderEdgeClip(
                                fragment.ViewNodeId(),
                                phase,
                                &corner_clips[0],
                                first_antialias,
                            ),
                            self.node,
                        );
                        self.context.borrow_mut().Append(
                            BorderEdgeClip(
                                fragment.ViewNodeId(),
                                phase,
                                &corner_clips[1],
                                second_antialias,
                            ),
                            self.node,
                        );
                    }
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kDrawRect,
                            phase,
                            node_id: fragment.ViewNodeId(),
                            rect: outer,
                            color: border_color(edge),
                            line_style: BorderLineStyle::kSolid,
                            ..Default::default()
                        },
                        self.node,
                    );
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kRestore,
                            phase,
                            node_id: fragment.ViewNodeId(),
                            ..Default::default()
                        },
                        self.node,
                    );
                }
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kRestore,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        ..Default::default()
                    },
                    self.node,
                );
            }
            return;
        }
        if outer_radii.HasRadius() {
            let outer = PaintRect {
                x,
                y,
                width,
                height,
            };
            let inset_rect = |inset: Edges| PaintRect {
                x: x + inset.left,
                y: y + inset.top,
                width: (width - inset.left - inset.right).max(0.0),
                height: (height - inset.top - inset.bottom).max(0.0),
            };
            let scaled_insets = |scale: f64| Edges {
                top: widths[0] * scale,
                right: widths[1] * scale,
                bottom: widths[2] * scale,
                left: widths[3] * scale,
            };
            let full_insets = scaled_insets(1.0);
            let inner = inset_rect(full_insets);
            let edge_polygons = BorderEdgePolygons(&outer, &inner);
            let half_insets = scaled_insets(0.5);
            let centerline = inset_rect(half_insets);
            let center_radii = ResolveCornerRadiiForStyle(computed_style, sides, size, half_insets);
            let center_path = RoundedRectPath(&centerline, &center_radii);
            let append_ring = |outer_inset: Edges,
                               inner_inset: Edges,
                               color: Color,
                               line_style: BorderLineStyle| {
                let ring_outer_radii = ResolveCornerRadiiForStyle(computed_style, sides, size, outer_inset);
                let ring_inner_radii = ResolveCornerRadiiForStyle(computed_style, sides, size, inner_inset);
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kDrawDoubleRoundedRect,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        rect: inset_rect(outer_inset),
                        inner_rect: inset_rect(inner_inset),
                        color,
                        line_style,
                        corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                            &ring_outer_radii,
                        ),
                        inner_corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                            &ring_inner_radii,
                        ),
                        corner_radii: ring_outer_radii,
                        inner_corner_radii: ring_inner_radii,
                        ..Default::default()
                    },
                    self.node,
                );
            };
            if IsVisible(self.node, &outer) {
                for (edge, width) in widths.iter().enumerate() {
                    if *width <= 0.0
                        || matches!(
                            style.BorderStyles()[edge],
                            BorderLineStyle::kNone | BorderLineStyle::kHidden
                        )
                        || !border_has_alpha(edge)
                    {
                        continue;
                    }
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kSave,
                            phase,
                            node_id: fragment.ViewNodeId(),
                            ..Default::default()
                        },
                        self.node,
                    );
                    self.context.borrow_mut().Append(
                        BorderEdgeClip(fragment.ViewNodeId(), phase, &edge_polygons[edge], false),
                        self.node,
                    );
                    let line_style = style.BorderStyles()[edge];
                    let color = border_color(edge);
                    if matches!(
                        line_style,
                        BorderLineStyle::kDashed | BorderLineStyle::kDotted
                    ) {
                        let mut item = DisplayItem {
                            r#type: DisplayItemType::kStrokePath,
                            phase,
                            node_id: fragment.ViewNodeId(),
                            rect: outer,
                            color,
                            line_style,
                            stroke_width: *width,
                            corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                                &center_radii,
                            ),
                            corner_radii: center_radii,
                            ..Default::default()
                        };
                        item.path = center_path.clone();
                        if line_style == BorderLineStyle::kDashed {
                            item.dash_intervals = vec![3.0 * width, 3.0 * width];
                        } else {
                            item.dash_intervals = vec![0.0, 2.0 * width];
                            item.round_cap = true;
                        }
                        self.context.borrow_mut().Append(item, self.node);
                    } else if line_style == BorderLineStyle::kDouble && *width >= 3.0 {
                        append_ring(
                            Edges::default(),
                            scaled_insets(1.0 / 3.0),
                            color,
                            line_style,
                        );
                        append_ring(scaled_insets(2.0 / 3.0), full_insets, color, line_style);
                    } else if matches!(
                        line_style,
                        BorderLineStyle::kGroove | BorderLineStyle::kRidge
                    ) {
                        let outer_style = if line_style == BorderLineStyle::kGroove {
                            BorderLineStyle::kInset
                        } else {
                            BorderLineStyle::kOutset
                        };
                        let inner_style = if line_style == BorderLineStyle::kGroove {
                            BorderLineStyle::kOutset
                        } else {
                            BorderLineStyle::kInset
                        };
                        append_ring(
                            Edges::default(),
                            half_insets,
                            styled_border_color(edge, outer_style),
                            BorderLineStyle::kSolid,
                        );
                        append_ring(
                            half_insets,
                            full_insets,
                            styled_border_color(edge, inner_style),
                            BorderLineStyle::kSolid,
                        );
                    } else {
                        append_ring(
                            Edges::default(),
                            full_insets,
                            styled_border_color(edge, line_style),
                            BorderLineStyle::kSolid,
                        );
                    }
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kRestore,
                            phase,
                            node_id: fragment.ViewNodeId(),
                            ..Default::default()
                        },
                        self.node,
                    );
                }
            }
            return;
        }
        let rects = [
            PaintRect {
                x,
                y,
                width,
                height: widths[0],
            },
            PaintRect {
                x: x + width - widths[1],
                y,
                width: widths[1],
                height,
            },
            PaintRect {
                x,
                y: y + height - widths[2],
                width,
                height: widths[2],
            },
            PaintRect {
                x,
                y,
                width: widths[3],
                height,
            },
        ];
        // BorderEdge::ShouldRender (border_edge.cc): present, non-zero width,
        // a rendering style and a non-transparent color.
        let should_render = |edge: usize| {
            widths[edge] > 0.0
                && !matches!(
                    style.BorderStyles()[edge],
                    BorderLineStyle::kNone | BorderLineStyle::kHidden
                )
                && border_has_alpha(edge)
        };
        // ComplexBorderInfo (box_border_painter.cc:1168-1205) paints the
        // visible sides sorted by alpha, style priority, then side priority;
        // PaintOpacityGroup (1549-1551) treats missing and transparent edges
        // as completed for the overdraw logic.
        let mut paint_order: Vec<usize> = (0..4).filter(|edge| should_render(*edge)).collect();
        paint_order.sort_by(|&a, &b| {
            raw_border_color(a)
                .alpha
                .partial_cmp(&raw_border_color(b).alpha)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(
                    BorderStylePriority(style.BorderStyles()[a])
                        .cmp(&BorderStylePriority(style.BorderStyles()[b])),
                )
                .then(BORDER_SIDE_PRIORITY[a].cmp(&BORDER_SIDE_PRIORITY[b]))
        });
        let mut completed_edges = [
            !should_render(0),
            !should_render(1),
            !should_render(2),
            !should_render(3),
        ];
        // BoxBorderPainter::ComputeMiter (box_border_painter.cc:1683-1712).
        let compute_miter = |edge: usize, adjacent: usize, completed: &[bool; 4]| {
            // No miters for missing edges (BorderEdge::UsedWidth).
            if widths[adjacent] <= 0.0 {
                return BorderMiter::kNoMiter;
            }
            let adjacent_style = style.BorderStyles()[adjacent];
            // WillOverdraw: the adjacent side is still to be drawn and fills
            // the border area, so it overdraws this corner.
            if !completed[adjacent] && BorderStyleFillsBorderArea(adjacent_style) {
                return BorderMiter::kNoMiter;
            }
            // ColorsMatchAtCorner (2485-2495): a present but transparent
            // adjacent edge never matches, so a lone visible side is still
            // mitered against it (the CSS triangle).
            let colors_match = should_render(adjacent)
                && raw_border_color(edge) == raw_border_color(adjacent)
                && !BorderStyleHasUnmatchedColorsAtCorner(style.BorderStyles()[edge], edge, adjacent);
            if !colors_match {
                return BorderMiter::kSoftMiter;
            }
            if BorderStylesRequireMiter(edge, adjacent, style.BorderStyles()[edge], adjacent_style) {
                return BorderMiter::kHardMiter;
            }
            BorderMiter::kNoMiter
        };
        for edge in paint_order {
            let edge_width = &widths[edge];
            // PaintOneBorderSide (box_border_painter.cc:1728-1783): adjacent
            // sides are (left, right) for top/bottom and (top, bottom) for
            // left/right.
            let (adjacent1, adjacent2) = if edge == 0 || edge == 2 { (3, 1) } else { (0, 2) };
            let miter1 = compute_miter(edge, adjacent1, &completed_edges);
            let miter2 = compute_miter(edge, adjacent2, &completed_edges);
            completed_edges[edge] = true;
            // box_border_painter.cc:1615-1684. Record every side in the
            // box decoration so a cached drawing survives a cull rect move.
            let line_style = style.BorderStyles()[edge];
            if matches!(
                line_style,
                BorderLineStyle::kDashed | BorderLineStyle::kDotted
            ) {
                // PaintOneBorderSide (box_border_painter.cc:1759-1782): a
                // stroked style needs ClipBorderSidePolygon for any miter
                // (MitersRequireClipping, StyleRequiresClipPolygon), then
                // DrawLineForBoxSide strokes the whole side rect.
                let side_rect = rects[edge];
                let horizontal = edge == 0 || edge == 2;
                let thickness_px =
                    (if horizontal { side_rect.height } else { side_rect.width }) as i32;
                let length = if horizontal { side_rect.width } else { side_rect.height };
                if thickness_px <= 0 || length <= 0.0 {
                    continue;
                }
                let should_clip =
                    miter1 != BorderMiter::kNoMiter || miter2 != BorderMiter::kNoMiter;
                if should_clip {
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kSave,
                            phase,
                            node_id: fragment.ViewNodeId(),
                            ..Default::default()
                        },
                        self.node,
                    );
                    let outer = PaintRect {
                        x,
                        y,
                        width,
                        height,
                    };
                    let inner = PaintRect {
                        x: x + widths[3],
                        y: y + widths[0],
                        width: (width - widths[1] - widths[3]).max(0.0),
                        height: (height - widths[0] - widths[2]).max(0.0),
                    };
                    // ClipBorderSidePolygon (2038-2465): equal miters clip
                    // with the side's quad; otherwise one clip per mitered
                    // end, each with that miter's antialiasing.
                    let clips: Vec<(bool, bool, BorderMiter)> = if miter1 == miter2 {
                        vec![(true, true, miter1)]
                    } else {
                        [(true, false, miter1), (false, true, miter2)]
                            .into_iter()
                            .filter(|(_, _, miter)| *miter != BorderMiter::kNoMiter)
                            .collect()
                    };
                    for (first, second, miter) in clips {
                        self.context.borrow_mut().Append(
                            BorderEdgeClip(
                                fragment.ViewNodeId(),
                                phase,
                                &BorderSideMiterPolygon(edge, &outer, &inner, first, second),
                                miter == BorderMiter::kSoftMiter,
                            ),
                            self.node,
                        );
                    }
                }
                DrawDashedOrDottedBoxSide(
                    self.node,
                    self.context,
                    phase,
                    side_rect,
                    horizontal,
                    border_color(edge),
                    thickness_px,
                    length,
                    line_style,
                );
                if should_clip {
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kRestore,
                            phase,
                            node_id: fragment.ViewNodeId(),
                            ..Default::default()
                        },
                        self.node,
                    );
                }
                continue;
            }
            if line_style == BorderLineStyle::kDouble && *edge_width >= 3.0 {
                let band = edge_width / 3.0;
                let bands = match edge {
                    0 => [
                        PaintRect {
                            x,
                            y,
                            width,
                            height: band,
                        },
                        PaintRect {
                            x,
                            y: y + 2.0 * band,
                            width,
                            height: band,
                        },
                    ],
                    1 => [
                        PaintRect {
                            x: x + width - band,
                            y,
                            width: band,
                            height,
                        },
                        PaintRect {
                            x: x + width - 3.0 * band,
                            y,
                            width: band,
                            height,
                        },
                    ],
                    2 => [
                        PaintRect {
                            x,
                            y: y + height - band,
                            width,
                            height: band,
                        },
                        PaintRect {
                            x,
                            y: y + height - 3.0 * band,
                            width,
                            height: band,
                        },
                    ],
                    _ => [
                        PaintRect {
                            x,
                            y,
                            width: band,
                            height,
                        },
                        PaintRect {
                            x: x + 2.0 * band,
                            y,
                            width: band,
                            height,
                        },
                    ],
                };
                for band_rect in bands {
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kDrawRect,
                            phase,
                            node_id: fragment.ViewNodeId(),
                            rect: band_rect,
                            color: border_color(edge),
                            line_style,
                            ..Default::default()
                        },
                        self.node,
                    );
                }
                continue;
            }
            if matches!(
                line_style,
                BorderLineStyle::kGroove | BorderLineStyle::kRidge
            ) {
                let (outer_rect, inner_rect) = SplitBorderEdgeRect(rects[edge], edge);
                let outer_style = if line_style == BorderLineStyle::kGroove {
                    BorderLineStyle::kInset
                } else {
                    BorderLineStyle::kOutset
                };
                let inner_style = if line_style == BorderLineStyle::kGroove {
                    BorderLineStyle::kOutset
                } else {
                    BorderLineStyle::kInset
                };
                for (rect, color) in [
                    (outer_rect, styled_border_color(edge, outer_style)),
                    (inner_rect, styled_border_color(edge, inner_style)),
                ] {
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kDrawRect,
                            phase,
                            node_id: fragment.ViewNodeId(),
                            rect,
                            color,
                            line_style: BorderLineStyle::kSolid,
                            ..Default::default()
                        },
                        self.node,
                    );
                }
                continue;
            }
            // DrawLineForBoxSide -> DrawSolidBoxSide (box_border_painter.cc:
            // 862-919,921-979): with a miter on either end the solid, inset
            // or outset side is filled as an antialiased quad whose mitered
            // ends step in by the adjacent widths. A hard miter clips with
            // ClipBorderSidePolygon (2038) in Chromium; for a straight side
            // that polygon's diagonal is the same quad edge, drawn without
            // antialiasing (MitersRequireClipping, 1714-1726).
            if miter1 != BorderMiter::kNoMiter || miter2 != BorderMiter::kNoMiter {
                let adjacent_width1 = if miter1 != BorderMiter::kNoMiter {
                    widths[adjacent1]
                } else {
                    0.0
                };
                let adjacent_width2 = if miter2 != BorderMiter::kNoMiter {
                    widths[adjacent2]
                } else {
                    0.0
                };
                let side_rect = rects[edge];
                let (x1, y1) = (side_rect.x, side_rect.y);
                let (x2, y2) = (side_rect.x + side_rect.width, side_rect.y + side_rect.height);
                let point = |x: f64, y: f64| Offset { x, y };
                let quad = match edge {
                    0 => [
                        point(x1, y1),
                        point(x1 + adjacent_width1, y2),
                        point(x2 - adjacent_width2, y2),
                        point(x2, y1),
                    ],
                    2 => [
                        point(x1 + adjacent_width1, y1),
                        point(x1, y2),
                        point(x2, y2),
                        point(x2 - adjacent_width2, y1),
                    ],
                    3 => [
                        point(x1, y1),
                        point(x1, y2),
                        point(x2, y2 - adjacent_width2),
                        point(x2, y1 + adjacent_width1),
                    ],
                    _ => [
                        point(x1, y1 + adjacent_width1),
                        point(x1, y2 - adjacent_width2),
                        point(x2, y2),
                        point(x2, y1),
                    ],
                };
                let path = [
                    PaintPathVerb::kMoveTo,
                    PaintPathVerb::kLineTo,
                    PaintPathVerb::kLineTo,
                    PaintPathVerb::kLineTo,
                ]
                .into_iter()
                .zip(quad)
                .map(|(verb, point)| PaintPathCommand {
                    verb,
                    point,
                    ..Default::default()
                })
                .chain(std::iter::once(PaintPathCommand {
                    verb: PaintPathVerb::kClose,
                    ..Default::default()
                }))
                .collect();
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kDrawPath,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        rect: side_rect,
                        color: styled_border_color(edge, line_style),
                        line_style: BorderLineStyle::kSolid,
                        path,
                        antialias: miter1 != BorderMiter::kHardMiter
                            && miter2 != BorderMiter::kHardMiter,
                        ..Default::default()
                    },
                    self.node,
                );
                continue;
            }
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect: rects[edge],
                    color: styled_border_color(edge, line_style),
                    line_style,
                    stroke_width: *edge_width,
                    corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                        &outer_radii,
                    ),
                    corner_radii: outer_radii,
                    ..Default::default()
                },
                self.node,
            );
        }
        let one_pixel_solid_border = sides.HasAllSides()
            && widths.iter().all(|width| *width == 1.0)
            && style
                .BorderStyles()
                .iter()
                .all(|line| *line == BorderLineStyle::kSolid)
            && (alpha_mask || border_colors.iter().all(|color| color.alpha >= 1.0));
        if one_pixel_solid_border {
            let channel = |first: f32, second: f32| {
                let first_byte = (first * 255.0).round() as i32;
                let second_byte = (second * 255.0).round() as i32;
                ((first_byte + second_byte) / 2) as f32 / 255.0
            };
            let average = |a: Color, b: Color| Color {
                red: channel(a.red, b.red),
                green: channel(a.green, b.green),
                blue: channel(a.blue, b.blue),
                alpha: 1.0,
            };
            let corners = [
                PaintRect {
                    x,
                    y,
                    width: 1.0,
                    height: 1.0,
                },
                PaintRect {
                    x: x + width - 1.0,
                    y,
                    width: 1.0,
                    height: 1.0,
                },
                PaintRect {
                    x: x + width - 1.0,
                    y: y + height - 1.0,
                    width: 1.0,
                    height: 1.0,
                },
                PaintRect {
                    x,
                    y: y + height - 1.0,
                    width: 1.0,
                    height: 1.0,
                },
            ];
            const ADJACENT: [[usize; 2]; 4] = [[0, 3], [0, 1], [2, 1], [2, 3]];
            for (corner, corner_rect) in corners.into_iter().enumerate() {
                let first = raw_border_color(ADJACENT[corner][0]);
                let second = raw_border_color(ADJACENT[corner][1]);
                if first == second {
                    continue;
                }
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kDrawRect,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        rect: corner_rect,
                        color: auto_dark_color(average(first, second)),
                        line_style: BorderLineStyle::kSolid,
                        antialias: false,
                        ..Default::default()
                    },
                    self.node,
                );
            }
        }
    }
}

// cpp: paint/box_border_painter.h MiterType
#[derive(Clone, Copy, PartialEq, Eq)]
enum BorderMiter {
    kNoMiter,
    kSoftMiter,
    kHardMiter,
}

// cpp: paint/box_border_painter.cc:370-375 kSidePriority, indexed by
// BoxSide (top, right, bottom, left).
const BORDER_SIDE_PRIORITY: [u8; 4] = [0, 2, 1, 3];

// cpp: paint/box_border_painter.cc:355-366 kStylePriority
fn BorderStylePriority(style: BorderLineStyle) -> u8 {
    match style {
        BorderLineStyle::kNone | BorderLineStyle::kHidden => 0,
        BorderLineStyle::kDotted | BorderLineStyle::kDashed | BorderLineStyle::kDouble => 1,
        BorderLineStyle::kInset
        | BorderLineStyle::kGroove
        | BorderLineStyle::kOutset
        | BorderLineStyle::kRidge => 2,
        BorderLineStyle::kSolid => 3,
    }
}

// cpp: paint/box_border_painter.cc:64-67
fn BorderStyleFillsBorderArea(style: BorderLineStyle) -> bool {
    !matches!(
        style,
        BorderLineStyle::kDotted | BorderLineStyle::kDashed | BorderLineStyle::kDouble
    )
}

fn BorderStyleIsDottedOrDashed(style: BorderLineStyle) -> bool {
    matches!(style, BorderLineStyle::kDotted | BorderLineStyle::kDashed)
}

// cpp: paint/box_border_painter.cc:81-97. Sides are BoxSide indices
// (top 0, right 1, bottom 2, left 3).
fn BorderStyleHasUnmatchedColorsAtCorner(style: BorderLineStyle, side: usize, adjacent: usize) -> bool {
    if matches!(
        style,
        BorderLineStyle::kInset
            | BorderLineStyle::kGroove
            | BorderLineStyle::kRidge
            | BorderLineStyle::kOutset
    ) {
        let pair = (side.min(adjacent), side.max(adjacent));
        return pair == (0, 1) || pair == (2, 3);
    }
    false
}

// cpp: paint/box_border_painter.cc:117-135
fn BorderStylesRequireMiter(
    side: usize,
    adjacent: usize,
    style: BorderLineStyle,
    adjacent_style: BorderLineStyle,
) -> bool {
    if style == BorderLineStyle::kDouble
        || matches!(
            adjacent_style,
            BorderLineStyle::kDouble | BorderLineStyle::kGroove | BorderLineStyle::kRidge
        )
    {
        return true;
    }
    if BorderStyleIsDottedOrDashed(style) != BorderStyleIsDottedOrDashed(adjacent_style) {
        return true;
    }
    if style != adjacent_style {
        return true;
    }
    BorderStyleHasUnmatchedColorsAtCorner(style, side, adjacent)
}

// cpp: paint/box_border_painter.cc:612-615
fn DarkenBoxSide(edge: usize, style: BorderLineStyle) -> bool {
    let is_top_or_left = matches!(edge, 0 | 3);
    is_top_or_left == (style == BorderLineStyle::kInset)
}

// cpp: platform/graphics/color.cc:1133-1176
fn LightColor(color: Color) -> Color {
    let maximum = color.red.max(color.green).max(color.blue).clamp(0.0, 1.0);
    if maximum == 0.0 {
        return Color {
            red: 84.0 / 255.0,
            green: 84.0 / 255.0,
            blue: 84.0 / 255.0,
            alpha: color.alpha,
        };
    }
    let multiplier = (maximum + 0.33).min(1.0) / maximum;
    Color {
        red: QuantizeColorChannel(color.red * multiplier),
        green: QuantizeColorChannel(color.green * multiplier),
        blue: QuantizeColorChannel(color.blue * multiplier),
        alpha: color.alpha,
    }
}

// cpp: platform/graphics/color.cc:1160-1176
fn DarkColor(color: Color) -> Color {
    if color.red == 1.0 && color.green == 1.0 && color.blue == 1.0 && color.alpha == 1.0 {
        return Color {
            red: 171.0 / 255.0,
            green: 171.0 / 255.0,
            blue: 171.0 / 255.0,
            alpha: 1.0,
        };
    }
    let maximum = color.red.max(color.green).max(color.blue).clamp(0.0, 1.0);
    let multiplier = if maximum == 0.0 {
        0.0
    } else {
        ((maximum - 0.33) / maximum).max(0.0)
    };
    Color {
        red: QuantizeColorChannel(color.red * multiplier),
        green: QuantizeColorChannel(color.green * multiplier),
        blue: QuantizeColorChannel(color.blue * multiplier),
        alpha: color.alpha,
    }
}

fn QuantizeColorChannel(channel: f32) -> f32 {
    (channel.clamp(0.0, 1.0) * 255.0).round() / 255.0
}

fn LinearSrgbChannel(channel: f32) -> f32 {
    let channel = channel.clamp(0.0, 1.0);
    if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

fn RelativeLuminance(color: Color) -> f32 {
    0.2126 * LinearSrgbChannel(color.red)
        + 0.7152 * LinearSrgbChannel(color.green)
        + 0.0722 * LinearSrgbChannel(color.blue)
}

// TableDefaultBorderColorCurrentColor is stable at this Chromium revision.
// cpp: paint/box_border_painter.cc:617-635
fn CalculateInsetOutsetColor(is_darken: bool, color: Color) -> Color {
    const BASE_DARK_COLOR_LUMINANCE: f32 = 0.014443844;
    const BASE_LIGHT_COLOR_LUMINANCE: f32 = 0.83077;
    let luminance = RelativeLuminance(color);
    if luminance <= BASE_DARK_COLOR_LUMINANCE {
        return if is_darken {
            LightColor(color)
        } else {
            LightColor(LightColor(color))
        };
    }
    if is_darken {
        return DarkColor(color);
    }
    if luminance > BASE_LIGHT_COLOR_LUMINANCE {
        color
    } else {
        LightColor(color)
    }
}

fn StyledBorderColor(edge: usize, style: BorderLineStyle, color: Color, alpha_mask: bool) -> Color {
    if alpha_mask {
        return color;
    }
    if matches!(style, BorderLineStyle::kInset | BorderLineStyle::kOutset) {
        CalculateInsetOutsetColor(DarkenBoxSide(edge, style), color)
    } else {
        color
    }
}

// cpp: paint/box_border_painter.cc:773-843
fn SplitBorderEdgeRect(rect: PaintRect, edge: usize) -> (PaintRect, PaintRect) {
    if matches!(edge, 0 | 2) {
        let first_height = (rect.height * 0.5).ceil();
        let first = PaintRect {
            height: first_height,
            ..rect
        };
        let second = PaintRect {
            y: rect.y + first_height,
            height: (rect.height - first_height).max(0.0),
            ..rect
        };
        if edge == 0 {
            (first, second)
        } else {
            (second, first)
        }
    } else {
        let first_width = (rect.width * 0.5).ceil();
        let first = PaintRect {
            width: first_width,
            ..rect
        };
        let second = PaintRect {
            x: rect.x + first_width,
            width: (rect.width - first_width).max(0.0),
            ..rect
        };
        if edge == 3 {
            (first, second)
        } else {
            (second, first)
        }
    }
}

fn Intersects(a: &PaintRect, b: &PaintRect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

fn IsVisible(node: PaintObject<'_, '_>, rect: &PaintRect) -> bool {
    let Some(self_cull_rect) = node.self_cull_rect() else {
        return true;
    };
    Intersects(rect, &self_cull_rect)
}

// cpp: paint/box_border_painter.cc:990-996
fn LineIntersection(a: Offset, b: Offset, c: Offset, d: Offset) -> Offset {
    let ab_x = a.x - b.x;
    let ab_y = a.y - b.y;
    let cd_x = c.x - d.x;
    let cd_y = c.y - d.y;
    let denominator = ab_x * cd_y - ab_y * cd_x;
    if denominator.abs() < 1e-12 {
        return b;
    }
    let determinant_ab = a.x * b.y - a.y * b.x;
    let determinant_cd = c.x * d.y - c.y * d.x;
    Offset {
        x: (determinant_ab * cd_x - ab_x * determinant_cd) / denominator,
        y: (determinant_ab * cd_y - ab_y * determinant_cd) / denominator,
    }
}

// cpp: paint/box_border_painter.cc:1965-2465
pub fn RoundedBorderSideClips(
    outer: &PaintRect,
    inner: &PaintRect,
    inner_radii: &PaintCornerRadii,
) -> [Vec<PaintPathCommand>; 4] {
    let outer_right = outer.x + outer.width;
    let outer_bottom = outer.y + outer.height;
    let inner_right = inner.x + inner.width;
    let inner_bottom = inner.y + inner.height;
    let outer_corners = [
        Offset {
            x: outer.x,
            y: outer.y,
        },
        Offset {
            x: outer_right,
            y: outer.y,
        },
        Offset {
            x: outer_right,
            y: outer_bottom,
        },
        Offset {
            x: outer.x,
            y: outer_bottom,
        },
    ];
    let inner_corners = [
        Offset {
            x: inner.x,
            y: inner.y,
        },
        Offset {
            x: inner_right,
            y: inner.y,
        },
        Offset {
            x: inner_right,
            y: inner_bottom,
        },
        Offset {
            x: inner.x,
            y: inner_bottom,
        },
    ];
    let miter = [
        LineIntersection(
            outer_corners[0],
            inner_corners[0],
            Offset {
                x: inner.x + inner_radii.top_left.x,
                y: inner.y,
            },
            Offset {
                x: inner.x,
                y: inner.y + inner_radii.top_left.y,
            },
        ),
        LineIntersection(
            outer_corners[1],
            inner_corners[1],
            Offset {
                x: inner_right - inner_radii.top_right.x,
                y: inner.y,
            },
            Offset {
                x: inner_right,
                y: inner.y + inner_radii.top_right.y,
            },
        ),
        LineIntersection(
            outer_corners[2],
            inner_corners[2],
            Offset {
                x: inner_right,
                y: inner_bottom - inner_radii.bottom_right.y,
            },
            Offset {
                x: inner_right - inner_radii.bottom_right.x,
                y: inner_bottom,
            },
        ),
        LineIntersection(
            outer_corners[3],
            inner_corners[3],
            Offset {
                x: inner.x + inner_radii.bottom_left.x,
                y: inner_bottom,
            },
            Offset {
                x: inner.x,
                y: inner_bottom - inner_radii.bottom_left.y,
            },
        ),
    ];
    let path = |points: [Offset; 4]| {
        vec![
            PaintPathCommand {
                verb: PaintPathVerb::kMoveTo,
                point: points[0],
                ..Default::default()
            },
            PaintPathCommand {
                verb: PaintPathVerb::kLineTo,
                point: points[1],
                ..Default::default()
            },
            PaintPathCommand {
                verb: PaintPathVerb::kLineTo,
                point: points[2],
                ..Default::default()
            },
            PaintPathCommand {
                verb: PaintPathVerb::kLineTo,
                point: points[3],
                ..Default::default()
            },
            PaintPathCommand {
                verb: PaintPathVerb::kClose,
                ..Default::default()
            },
        ]
    };
    [
        path([outer_corners[0], miter[0], miter[1], outer_corners[1]]),
        path([outer_corners[1], miter[1], miter[2], outer_corners[2]]),
        path([outer_corners[2], miter[2], miter[3], outer_corners[3]]),
        path([outer_corners[3], miter[3], miter[0], outer_corners[0]]),
    ]
}

// cpp: paint/box_border_painter.cc:2038-2465
fn BorderEdgePolygons(outer: &PaintRect, inner: &PaintRect) -> [[Offset; 4]; 4] {
    let right = outer.x + outer.width;
    let bottom = outer.y + outer.height;
    let inner_right = inner.x + inner.width;
    let inner_bottom = inner.y + inner.height;
    let point = |x, y| Offset { x, y };
    [
        [
            point(outer.x, outer.y),
            point(right, outer.y),
            point(inner_right, inner.y),
            point(inner.x, inner.y),
        ],
        [
            point(right, outer.y),
            point(right, bottom),
            point(inner_right, inner_bottom),
            point(inner_right, inner.y),
        ],
        [
            point(right, bottom),
            point(outer.x, bottom),
            point(inner.x, inner_bottom),
            point(inner_right, inner_bottom),
        ],
        [
            point(outer.x, bottom),
            point(outer.x, outer.y),
            point(inner.x, inner.y),
            point(inner.x, inner_bottom),
        ],
    ]
}

/// The clip quad of one straight side for ClipBorderSidePolygon: the side's
/// BorderEdgePolygons quad, whose end at the first (left for top/bottom, top
/// for left/right) or second adjacent side keeps its diagonal miter only when
/// that end is mitered and is otherwise squared off along the side rect, as
/// the per-miter clipping quads built from the rectilinear bound do.
// cpp: paint/box_border_painter.cc:2038-2465 (non-rounded branch)
fn BorderSideMiterPolygon(
    edge: usize,
    outer: &PaintRect,
    inner: &PaintRect,
    miter_first: bool,
    miter_second: bool,
) -> [Offset; 4] {
    let mut polygon = BorderEdgePolygons(outer, inner)[edge];
    let right = outer.x + outer.width;
    let bottom = outer.y + outer.height;
    let inner_right = inner.x + inner.width;
    let inner_bottom = inner.y + inner.height;
    let point = |x, y| Offset { x, y };
    // Polygon order per side (BorderEdgePolygons): top [oTL, oTR, iTR, iTL],
    // right [oTR, oBR, iBR, iTR], bottom [oBR, oBL, iBL, iBR], left
    // [oBL, oTL, iTL, iBL]. (index of the first-adjacent inner point,
    // squared point), then the same for the second adjacent side.
    let (first, second) = match edge {
        0 => ((3, point(outer.x, inner.y)), (2, point(right, inner.y))),
        1 => ((3, point(inner_right, outer.y)), (2, point(inner_right, bottom))),
        2 => ((2, point(outer.x, inner_bottom)), (3, point(right, inner_bottom))),
        _ => ((2, point(inner.x, outer.y)), (3, point(inner.x, bottom))),
    };
    if !miter_first {
        polygon[first.0] = first.1;
    }
    if !miter_second {
        polygon[second.0] = second.1;
    }
    polygon
}

// cpp: paint/box_border_painter.cc:2038-2465
fn BorderEdgeClip(
    node_id: u64,
    phase: PaintPhase,
    polygon: &[Offset; 4],
    antialias: bool,
) -> DisplayItem {
    let mut clip = DisplayItem {
        r#type: DisplayItemType::kClipPath,
        phase,
        node_id,
        antialias,
        ..Default::default()
    };
    clip.path = [
        PaintPathVerb::kMoveTo,
        PaintPathVerb::kLineTo,
        PaintPathVerb::kLineTo,
        PaintPathVerb::kLineTo,
    ]
    .into_iter()
    .zip(*polygon)
    .map(|(verb, point)| PaintPathCommand {
        verb,
        point,
        ..Default::default()
    })
    .collect();
    clip
}

// cpp: paint/box_border_painter.cc:1965-2465
fn BorderEdgeCornerClips(
    edge: usize,
    outer: &PaintRect,
    inner: &PaintRect,
    radii: &PaintCornerRadii,
) -> [[Offset; 4]; 2] {
    let l = outer.x;
    let t = outer.y;
    let r = outer.x + outer.width;
    let b = outer.y + outer.height;
    let il = inner.x;
    let it = inner.y;
    let ir = inner.x + inner.width;
    let ib = inner.y + inner.height;
    let top = inner.y - outer.y;
    let right = r - ir;
    let bottom = b - ib;
    let left = inner.x - outer.x;
    const E: f64 = 0.1;
    let point = |x, y| Offset { x, y };
    match edge {
        0 => {
            let ly = t + (radii.top_left.y + top) * 0.5;
            let ry = t + (radii.top_right.y + top) * 0.5;
            let lx = if top > 0.0 {
                l + left * (ly - t) / top
            } else {
                il
            };
            let rx = if top > 0.0 {
                r - right * (ry - t) / top
            } else {
                ir
            };
            [
                [
                    point(l - E, t),
                    point(lx - E, ly),
                    point(r, ly),
                    point(r, t),
                ],
                [
                    point(l, t),
                    point(l, ry),
                    point(rx + E, ry),
                    point(r + E, t),
                ],
            ]
        }
        1 => {
            let tx = r - (radii.top_right.x + right) * 0.5;
            let bx = r - (radii.bottom_right.x + right) * 0.5;
            let ty = (if right > 0.0 {
                t + top * (r - tx) / right
            } else {
                it
            }) - E;
            let by = (if right > 0.0 {
                b - bottom * (r - bx) / right
            } else {
                ib
            }) + E;
            [
                [point(r, t - E), point(tx, ty), point(tx, b), point(r, b)],
                [point(r, t), point(bx, t), point(bx, by), point(r, b + E)],
            ]
        }
        2 => {
            let ry = b - (radii.bottom_right.y + bottom) * 0.5;
            let ly = b - (radii.bottom_left.y + bottom) * 0.5;
            let rx = if bottom > 0.0 {
                r - right * (b - ry) / bottom
            } else {
                ir
            };
            let lx = if bottom > 0.0 {
                l + left * (b - ly) / bottom
            } else {
                il
            };
            [
                [
                    point(r + E, b),
                    point(rx + E, ry),
                    point(l, ry),
                    point(l, b),
                ],
                [point(r, b), point(r, ly), point(lx, ly), point(l - E, b)],
            ]
        }
        _ => {
            let bx = l
                + (radii.bottom_left.x * left * left / (left * left + bottom * bottom).max(1e-9))
                    .max((radii.bottom_left.x + left) * 0.5);
            let tx = l
                + (radii.top_left.x * left * left / (left * left + top * top).max(1e-9))
                    .max((radii.top_left.x + left) * 0.5);
            let by = (if left > 0.0 {
                b - bottom * (bx - l) / left
            } else {
                ib
            }) + E;
            let ty = (if left > 0.0 {
                t + top * (tx - l) / left
            } else {
                it
            }) - E;
            [
                [point(l, b + E), point(bx, by), point(bx, t), point(l, t)],
                [point(l, b), point(tx, b), point(tx, ty), point(l, t - E)],
            ]
        }
    }
}

// cpp: paint/box_border_painter.cc:1965-2465
fn CombinedBorderEdgeClip(
    edge: usize,
    outer: &PaintRect,
    inner: &PaintRect,
    clips: &[[Offset; 4]; 2],
    first_adjacent_renders: bool,
    second_adjacent_renders: bool,
) -> [Offset; 4] {
    let l = outer.x;
    let t = outer.y;
    let r = outer.x + outer.width;
    let b = outer.y + outer.height;
    let il = inner.x;
    let it = inner.y;
    let ir = inner.x + inner.width;
    let ib = inner.y + inner.height;
    const E: f64 = 0.1;
    let point = |x, y| Offset { x, y };
    match edge {
        0 => [
            point(l, t),
            if first_adjacent_renders {
                point(clips[0][1].x + E, clips[0][1].y)
            } else {
                point(l, it)
            },
            if second_adjacent_renders {
                point(clips[1][2].x - E, clips[1][2].y)
            } else {
                point(r, it)
            },
            point(r, t),
        ],
        1 => [
            point(r, t),
            if first_adjacent_renders {
                point(clips[0][1].x, clips[0][1].y + E)
            } else {
                point(ir, t)
            },
            if second_adjacent_renders {
                point(clips[1][2].x, clips[1][2].y - E)
            } else {
                point(ir, b)
            },
            point(r, b),
        ],
        2 => [
            point(r, b),
            if first_adjacent_renders {
                point(clips[0][1].x - E, clips[0][1].y)
            } else {
                point(r, ib)
            },
            if second_adjacent_renders {
                point(clips[1][2].x + E, clips[1][2].y)
            } else {
                point(l, ib)
            },
            point(l, b),
        ],
        _ => [
            point(l, b),
            if first_adjacent_renders {
                point(clips[0][1].x, clips[0][1].y - E)
            } else {
                point(il, b)
            },
            if second_adjacent_renders {
                point(clips[1][2].x, clips[1][2].y + E)
            } else {
                point(il, t)
            },
            point(l, t),
        ],
    }
}
