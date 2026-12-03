#![allow(non_snake_case)]

// Painter family: replaced. Names only its own family's modules, the
// painter base, paint_artifact, prepaint, layout and value roots; other
// families are reached through the PainterRegistry.

use std::cell::RefCell;

use paint_input_types::layout_input_types::Color;

use crate::paint_object::FragmentPaintOffset;
use crate::display_item_id::DisplayItemIdType;
use crate::drawing_recorder::DrawingRecorder;
use crate::paint_auto_dark_mode::{ElementRole, InvertColorIfNeededForStyle};
use paint_painter_base::visited_dependent_color::{VisitedDependentColor, ColorLonghand};
use crate::paint_context::PaintContext;
use crate::paint_engine::{DisplayItem, DisplayItemType, PaintPhase};
use crate::paint_info::PaintInfo;
use crate::paint_object::PaintObject;
use crate::PaintRect;

// Chromium: core/paint/frame_set_painter.cc:17-19.
const BORDER_START_EDGE_COLOR: Color = Color {
    red: 170.0 / 255.0,
    green: 170.0 / 255.0,
    blue: 170.0 / 255.0,
    alpha: 1.0,
};
const BORDER_END_EDGE_COLOR: Color = Color {
    red: 0.0,
    green: 0.0,
    blue: 0.0,
    alpha: 1.0,
};
const BORDER_FILL_COLOR: Color = Color {
    red: 208.0 / 255.0,
    green: 208.0 / 255.0,
    blue: 208.0 / 255.0,
    alpha: 1.0,
};

// GraphicsContext applies the same cull admission to emitted drawing ops.  Keep
// the explicit predicate here because FrameSetPainter::PaintColumnBorder has an
// early cull return in Chromium (core/paint/frame_set_painter.cc:136-137).
fn Intersects(a: &PaintRect, b: &PaintRect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

// Chromium: core/paint/frame_set_painter.cc:21-25.
fn IsVisible(node: PaintObject<'_, '_>, rect: &PaintRect) -> bool {
    let Some(cull_rect) = node.cull_rect() else {
        return true;
    };
    Intersects(rect, &cull_rect)
}

// cpp: paint/frame_set_painter.cc:26-30
fn ShouldPaintBorderAfter(allow_border: &[bool], index: usize) -> bool {
    allow_border.len() >= 2 && index + 1 < allow_border.len() - 1 && allow_border[index + 1]
}

// Chromium entity: core/paint/frame_set_painter.h:23-48.
pub struct FrameSetPainter<'n, 'f, 'c, 'o> {
    node: PaintObject<'n, 'f>,
    context: &'c RefCell<PaintContext<'o>>,
}

impl<'n, 'f, 'c, 'o> FrameSetPainter<'n, 'f, 'c, 'o> {
    // Chromium: core/paint/frame_set_painter.h:27-30.
    pub fn new(node: PaintObject<'n, 'f>, context: &'c RefCell<PaintContext<'o>>) -> Self {
        Self { node, context }
    }

    // Chromium: core/paint/frame_set_painter.cc:117-129,140-152.
    fn AppendRect(&self, info: &PaintInfo<'c, 'o>, rect: PaintRect, color: Color) {
        if rect.width <= 0.0 || rect.height <= 0.0 || !IsVisible(self.node, &rect) {
            return;
        }
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        // PaintAutoDarkMode(style, kBackground) over the frameset's
        // ComputedStyle (frame_set_painter.cc:121,145). The pause bit is
        // GraphicsContext auto-dark state PrePaint leaves on the sidecar
        // (TODO(LC2): no borrowed accessor yet).
        let color = InvertColorIfNeededForStyle(
            self.node.Style(),
            fragment.paint.style.auto_dark_mode_paused(),
            color,
            ElementRole::kBackground,
        );
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kDrawRect,
                phase: info.phase,
                node_id: fragment.ViewNodeId(),
                rect,
                color,
                ..Default::default()
            },
            self.node,
        );
    }

    // Chromium: core/paint/frame_set_painter.cc:112-130.
    fn PaintRowBorder(&self, info: &PaintInfo<'c, 'o>, rect: PaintRect, fill: Color) {
        self.AppendRect(info, rect, fill);
        if rect.height < 3.0 {
            return;
        }
        self.AppendRect(
            info,
            PaintRect {
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: 1.0,
            },
            BORDER_START_EDGE_COLOR,
        );
        self.AppendRect(
            info,
            PaintRect {
                x: rect.x,
                y: rect.y + rect.height - 1.0,
                width: rect.width,
                height: 1.0,
            },
            BORDER_END_EDGE_COLOR,
        );
    }

    // Chromium: core/paint/frame_set_painter.cc:132-153.
    fn PaintColumnBorder(&self, info: &PaintInfo<'c, 'o>, rect: PaintRect, fill: Color) {
        self.AppendRect(info, rect, fill);
        if rect.width < 3.0 {
            return;
        }
        self.AppendRect(
            info,
            PaintRect {
                x: rect.x,
                y: rect.y,
                width: 1.0,
                height: rect.height,
            },
            BORDER_START_EDGE_COLOR,
        );
        self.AppendRect(
            info,
            PaintRect {
                x: rect.x + rect.width - 1.0,
                y: rect.y,
                width: 1.0,
                height: rect.height,
            },
            BORDER_END_EDGE_COLOR,
        );
    }

    // Chromium: core/paint/frame_set_painter.cc:60-110. PaintObject and
    // PaintChildren (lines 29-58) are owned by the shared BoxFragmentPainter /
    // Paint walk; this method is called after those descendants.
    pub fn PaintBorders(&self, info: &PaintInfo<'c, 'o>) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        if info.phase != PaintPhase::kForeground {
            return;
        }
        // frame_set_painter.cc:67: `box_fragment.GetFrameSetLayoutData()`.
        let Some(data) = self
            .node
            .SourceCursor()
            .and_then(|cursor| cursor.GetFrameSetLayoutData())
        else {
            return;
        };
        if self.node.Children().is_empty() {
            return;
        }
        // Source: frame_set_painter.cc:60-66: the caller's paint offset,
        // FragmentData::PaintOffset (ScopedPaintState::PaintOffset).
        let paint_offset = FragmentPaintOffset(self.node);
        // FrameSetPainter::PaintBorders (.cc:66) owns one phase drawing for
        // all row/column borders, including their fill and beveled edge ops.
        let _drawing = DrawingRecorder::new(
            self.context,
            self.node,
            DisplayItemIdType::PaintPhaseToDrawingType(info.phase),
            PaintRect {
                x: paint_offset.x,
                y: paint_offset.y,
                width: fragment.ViewSize().width,
                height: fragment.ViewSize().height,
            },
        );
        let border_thickness = f64::from(data.border_thickness);
        if border_thickness <= 0.0 {
            return;
        }
        // frame_set_painter.cc:71-74: the frameset's
        // `VisitedDependentColor(GetCSSPropertyBorderLeftColor())`.
        let fill = if data.has_border_color {
            layout_style_paint::paint_style_export::ColorValue(VisitedDependentColor(
                self.node.Style(),
                ColorLonghand::kBorderLeftColor,
                None,
            ))
        } else {
            BORDER_FILL_COLOR
        };
        let mut children_remaining = self.node.Children().len();
        if children_remaining == 0 {
            return;
        }
        let mut y = paint_offset.y;
        for (row, row_size) in data.row_sizes.iter().enumerate() {
            let mut x = paint_offset.x;
            for (column, column_size) in data.col_sizes.iter().enumerate() {
                x += column_size.ToDouble();
                if ShouldPaintBorderAfter(&data.col_allow_border, column) {
                    let rect = self.node.PixelSnappedRect(&PaintRect {
                        x,
                        y,
                        width: border_thickness,
                        height: fragment.ViewSize().height - (y - paint_offset.y),
                    });
                    self.PaintColumnBorder(info, rect, fill);
                    x += border_thickness;
                }
                children_remaining -= 1;
                if children_remaining == 0 {
                    return;
                }
            }
            y += row_size.ToDouble();
            if ShouldPaintBorderAfter(&data.row_allow_border, row) {
                let rect = self.node.PixelSnappedRect(&PaintRect {
                    x: paint_offset.x,
                    y,
                    width: fragment.ViewSize().width,
                    height: border_thickness,
                });
                self.PaintRowBorder(info, rect, fill);
                y += border_thickness;
            }
        }
    }
}
