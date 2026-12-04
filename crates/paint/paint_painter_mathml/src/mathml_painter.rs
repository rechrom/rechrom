#![allow(non_snake_case)]

// Painter family: mathml. Names only its own family's modules, the
// painter base, paint_artifact, prepaint, layout and value roots; other
// families are reached through the PainterRegistry.
//
// MathMLPainter reads the painted box fragment and its live ComputedStyle
// (`box_fragment_.Style()`, `GetMathMLPaintInfo()`) as Chromium does: the
// fraction metrics and radical parameters are computed from the style at
// paint time (math_layout_utils.cc), the operator text from the
// MathMLPaintInfo shape result.

use std::cell::RefCell;

use foundation::{LayoutUnit, To};
use layout::result::{
    MathMLAxisHeight, MathMLFractionLineThickness, MathMLOperatorGlyphRuns, MathMLPaintInfo,
    MathMLRadicalVerticalGapAndRuleThickness, PhysicalBoxFragment,
};
use layout_style::style::computed_style::ComputedStyle;
use layout_style_paint::style_paint_values::ColorValue;
use layout_style_paint::visited_dependent_color::{ColorLonghand, VisitedDependentColor};
use paint_input_types::layout_input::Offset;
use paint_input_types::layout_input_types::Color;

use crate::box_painter_base::DecorationVisualRect;
use crate::display_item_id::DisplayItemIdType;
use crate::drawing_recorder::DrawingRecorder;
use crate::paint_auto_dark_mode::{ElementRole, InvertColorIfNeededForStyle};
use crate::paint_context::PaintContext;
use crate::paint_engine::{DisplayItem, DisplayItemType};
use crate::paint_info::PaintInfo;
use crate::paint_object::FragmentPaintOffset;
use crate::paint_object::PaintObject;
use crate::PaintRect;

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

#[inline]
fn Px(value: LayoutUnit) -> f64 {
    value.ToDouble()
}

// cpp: paint/mathml_painter.h:17-33
pub struct MathMLPainter<'n, 'f, 'c, 'o> {
    node: PaintObject<'n, 'f>,
    context: &'c RefCell<PaintContext<'o>>,
}

impl<'n, 'f, 'c, 'o> MathMLPainter<'n, 'f, 'c, 'o> {
    // cpp: paint/mathml_painter.h:21-22
    pub fn new(node: PaintObject<'n, 'f>, context: &'c RefCell<PaintContext<'o>>) -> Self {
        Self { node, context }
    }

    /// `box_fragment_` of the painter (mathml_painter.h:32).
    fn BoxFragment(&self) -> &'n PhysicalBoxFragment {
        self.node
            .SourceCursor()
            .and_then(|cursor| cursor.BoxFragment())
            .expect("MathMLPainter paints a box fragment")
    }

    /// `box_fragment_.Style()`.
    fn Style(&self) -> &'n ComputedStyle {
        self.node.Style()
    }

    /// `box_fragment_.GetMathMLPaintInfo()` of an operator or radical.
    fn GetMathMLPaintInfo(&self) -> &'n MathMLPaintInfo {
        self.node
            .SourceCursor()
            .and_then(|cursor| cursor.GetMathMLPaintInfo())
            .expect("MathML operator or radical carries MathMLPaintInfo")
    }

    /// `style.VisitedDependentColor(GetCSSPropertyColor())` under
    /// `PaintAutoDarkMode(style, ElementRole::kForeground)`
    /// (mathml_painter.cc:28-30,42-45). The auto-dark pause is PrePaint's
    /// GraphicsContext state, not a style value.
    fn ForegroundColor(&self) -> Color {
        let style = self.Style();
        let paused = self
            .node
            .Fragment()
            .is_some_and(|fragment| fragment.AutoDarkModePaused());
        InvertColorIfNeededForStyle(
            style,
            paused,
            ColorValue(VisitedDependentColor(style, ColorLonghand::kColor, None)),
            ElementRole::kForeground,
        )
    }

    // cpp: paint/mathml_painter.h:23
    // cpp: paint/mathml_painter.cc:164-188
    pub fn Paint(&self, info: &PaintInfo<'c, 'o>) {
        let Some(cursor) = self.node.SourceCursor() else {
            return;
        };
        let Some(box_fragment) = cursor.BoxFragment() else {
            return;
        };
        if !box_fragment.HasExtraMathMLPainting() {
            return;
        }
        // MathMLPainter::Paint (.cc:170) records the whole math decoration,
        // including all radical/operator glyph pieces and the fraction bar.
        let drawing_type = DisplayItemIdType::PaintPhaseToDrawingType(info.phase);
        if DrawingRecorder::UseCachedDrawingIfPossible(self.context, self.node, drawing_type) {
            return;
        }
        let _drawing = DrawingRecorder::new(
            self.context,
            self.node,
            drawing_type,
            DecorationVisualRect(self.node),
        );

        // Fraction (.cc:177-180).
        if box_fragment.IsMathMLFraction() {
            self.PaintFractionBar(info);
            return;
        }

        // Radical symbol (.cc:182-186).
        if self.GetMathMLPaintInfo().IsRadicalOperator() {
            self.PaintRadicalSymbol(info);
            return;
        }

        // Operator (.cc:188).
        self.PaintOperator(info);
    }

    // cpp: paint/mathml_painter.h:26
    // cpp: paint/mathml_painter.cc:19-32
    fn PaintBar(&self, info: &PaintInfo<'c, 'o>, mut rect: PaintRect) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        if !rect.x.is_finite()
            || !rect.y.is_finite()
            || !rect.width.is_finite()
            || !rect.height.is_finite()
            || rect.width <= 0.0
            || rect.height <= 0.0
        {
            return;
        }
        let rounded = |value: f64| (value + 0.5).floor();
        let snapped_size = |size: f64, location: f64| {
            let fraction = location - location.floor();
            let mut result = rounded(fraction + size) - rounded(fraction);
            if result == 0.0 && size.abs() > 4.0 / 64.0 {
                result = if size > 0.0 { 1.0 } else { -1.0 };
            }
            result
        };
        let snapped_width = snapped_size(rect.width, rect.x);
        let snapped_height = snapped_size(rect.height, rect.y);
        rect = PaintRect {
            x: rounded(rect.x),
            y: rounded(rect.y) - (snapped_height / 2.0).floor(),
            width: snapped_width,
            height: snapped_height,
        };
        if rect.width <= 0.0 || rect.height <= 0.0 || !IsVisible(self.node, &rect) {
            return;
        }
        let color = self.ForegroundColor();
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

    // cpp: paint/mathml_painter.h:27
    // cpp: paint/mathml_painter.cc:51-70
    fn PaintFractionBar(&self, info: &PaintInfo<'c, 'o>) {
        let box_fragment = self.BoxFragment();
        let style = self.Style();
        debug_assert!(style.IsHorizontalWritingMode());
        let line_thickness = MathMLFractionLineThickness(style);
        if line_thickness == LayoutUnit::default() {
            return;
        }
        let axis_height = MathMLAxisHeight(style);
        let Some(baseline) = box_fragment.FirstBaseline() else {
            return;
        };
        let borders = box_fragment.Borders();
        let padding = box_fragment.Padding();
        let width = Px(box_fragment.Size().width)
            - Px(borders.left)
            - Px(borders.right)
            - Px(padding.left)
            - Px(padding.right);
        let paint_offset = FragmentPaintOffset(self.node);
        self.PaintBar(
            info,
            PaintRect {
                x: paint_offset.x + Px(borders.left) + Px(padding.left),
                y: paint_offset.y + Px(baseline) - Px(axis_height),
                width,
                height: Px(line_thickness),
            },
        );
    }

    // cpp: paint/mathml_painter.cc:76-81,134-142,152-157
    // LogicalOffset::ConvertToPhysical in the horizontal writing mode MathML
    // boxes always have (DCHECK(IsHorizontalWritingMode())).
    fn LogicalToPhysicalX(&self, logical_offset: f64, inner_width: f64) -> f64 {
        if self.Style().IsLeftToRightDirection() {
            logical_offset
        } else {
            Px(self.BoxFragment().Size().width) - logical_offset - inner_width
        }
    }

    // cpp: paint/mathml_painter.h:30
    // cpp: paint/mathml_painter.cc:34-49
    fn PaintStretchyOrLargeOperator(&self, info: &PaintInfo<'c, 'o>, baseline_origin: Offset) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let box_fragment = self.BoxFragment();
        let color = self.ForegroundColor();
        let paint_offset = FragmentPaintOffset(self.node);
        let size = box_fragment.Size();
        for input_run in MathMLOperatorGlyphRuns(self.GetMathMLPaintInfo(), self.Style()) {
            let mut item = DisplayItem {
                r#type: DisplayItemType::kDrawGlyphRun,
                phase: info.phase,
                node_id: fragment.ViewNodeId(),
                rect: PaintRect {
                    x: paint_offset.x,
                    y: paint_offset.y,
                    width: Px(size.width),
                    height: Px(size.height),
                },
                color,
                font_face_index: input_run.font_face_index,
                font_variations: input_run.font_variations,
                font_size: input_run.font_size,
                baseline: baseline_origin.y,
                horizontal: input_run.horizontal,
                rtl: input_run.rtl,
                synthetic_bold: input_run.synthetic_bold,
                synthetic_italic: input_run.synthetic_italic,
                font_smoothing: input_run.font_smoothing,
                writing_mode: input_run.writing_mode,
                glyphs: input_run.glyphs,
                ..Default::default()
            };
            for glyph in std::sync::Arc::make_mut(&mut item.glyphs) {
                glyph.offset.x += paint_offset.x + baseline_origin.x;
                glyph.offset.y += paint_offset.y + baseline_origin.y;
            }
            if IsVisible(self.node, &item.rect) {
                self.context.borrow_mut().Append(item, self.node);
            }
        }
    }

    // cpp: paint/mathml_painter.h:28
    // cpp: paint/mathml_painter.cc:72-100
    fn PaintOperator(&self, info: &PaintInfo<'c, 'o>) {
        let box_fragment = self.BoxFragment();
        let parameters = self.GetMathMLPaintInfo();
        let borders = box_fragment.Borders();
        let padding = box_fragment.Padding();
        let operator_inline_size = Px(parameters.operator_inline_size);
        let content_width = Px(box_fragment.Size().width)
            - Px(borders.left)
            - Px(borders.right)
            - Px(padding.left)
            - Px(padding.right);
        let ltr = self.Style().IsLeftToRightDirection();
        let mut x = self.LogicalToPhysicalX(0.0, operator_inline_size)
            + Px(borders.left)
            + Px(padding.left);
        x += (content_width - operator_inline_size) / 2.0 * if ltr { 1.0 } else { -1.0 };
        self.PaintStretchyOrLargeOperator(
            info,
            Offset {
                x,
                y: Px(borders.top) + Px(padding.top) + Px(parameters.operator_ascent),
            },
        );
    }

    // cpp: paint/mathml_painter.h:29
    // cpp: paint/mathml_painter.cc:102-162
    fn PaintRadicalSymbol(&self, info: &PaintInfo<'c, 'o>) {
        let box_fragment = self.BoxFragment();
        let mut base_child_width = 0.0;
        let mut base_child_ascent = 0.0;
        if let Some(child) = box_fragment.Children().first() {
            let base_child = unsafe { &*To::<PhysicalBoxFragment>(child.get()) };
            base_child_width = Px(base_child.Size().width);
            base_child_ascent =
                Px(base_child.FirstBaseline().unwrap_or(base_child.Size().height));
        }
        let parameters = self.GetMathMLPaintInfo();
        let style = self.Style();
        debug_assert!(style.IsHorizontalWritingMode());

        // Paint the vertical symbol (.cc:118-143).
        // To<MathMLRadicalElement>(box_fragment_.GetNode())->HasIndex(): an
        // <mroot> has an index, an <msqrt> has none
        // (MathMLRadicalElement::HasIndex, mathml_radical_element.cc:16-18:
        // HasTagName(mathml_names::kMrootTag)), read on the real node.
        let has_index = self
            .node
            .SourceCursor()
            .and_then(|cursor| cursor.ViewLayoutObject())
            .and_then(|object| object.GetDOMNode())
            .is_some_and(|node| node.IsMathMLElement() && node.LocalName() == "mroot");
        let (vertical_gap, rule_thickness) =
            MathMLRadicalVerticalGapAndRuleThickness(style, has_index);
        let radical_base_ascent =
            base_child_ascent + Px(parameters.radical_base_margins.inline_start);
        let block_offset = Px(box_fragment
            .FirstBaseline()
            .unwrap_or(box_fragment.Size().height))
            - Px(vertical_gap)
            - radical_base_ascent;
        let borders = box_fragment.Borders();
        let padding = box_fragment.Padding();
        let inline_offset = Px(borders.left)
            + Px(padding.left)
            + parameters.radical_operator_inline_offset.map_or(0.0, Px);
        let operator_inline_size = Px(parameters.operator_inline_size);
        let symbol_x = self.LogicalToPhysicalX(inline_offset, operator_inline_size);
        self.PaintStretchyOrLargeOperator(
            info,
            Offset {
                x: symbol_x,
                y: block_offset + Px(parameters.operator_ascent),
            },
        );

        // Paint the horizontal overbar (.cc:145-161).
        if rule_thickness == LayoutUnit::default() {
            return;
        }
        let base_width = base_child_width
            + Px(parameters.radical_base_margins.inline_start)
            + Px(parameters.radical_base_margins.inline_end);
        let bar_inline = inline_offset + operator_inline_size;
        let bar_x = self.LogicalToPhysicalX(bar_inline, base_width);
        let paint_offset = FragmentPaintOffset(self.node);
        self.PaintBar(
            info,
            PaintRect {
                x: paint_offset.x + bar_x,
                y: paint_offset.y + block_offset,
                width: base_width,
                height: Px(rule_thickness),
            },
        );
    }
}
