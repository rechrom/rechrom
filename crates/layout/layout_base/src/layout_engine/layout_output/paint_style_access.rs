//! Borrowed style and Layout-computed paint data of a paint cursor.
//!
//! Chromium's painters read the painted fragment's live `ComputedStyle`
//! through `PhysicalFragment::Style()` / `FragmentItem::Style()`
//! (core/layout/physical_fragment.h, core/layout/inline/fragment_item.h) and
//! the Layout-computed paint data straight off the fragment's rare data
//! (`PhysicalBoxFragment::TableCollapsedBorders()`,
//! `GetMathMLPaintInfo()`, `GetFrameSetLayoutData()`, `InkOverflowRect()`;
//! core/layout/physical_box_fragment.h) or its LayoutBox's
//! `PaintLayerScrollableArea` (core/paint/scrollable_area_painter.cc). These
//! accessors lend exactly those owners for the cursor's lifetime `'a`, which
//! is the `LayoutPaintOutput<'_>` / `LayoutResultHandle` borrow the cursor was
//! made from (`PaintFragmentCursor::FromHandle`). Nothing is projected,
//! copied or allocated: they replace the `Export*` / `View*` projections
//! listed at the top of `fragment_tree.rs`.

use super::{FragmentCursor, PaintFragmentCursor};
use crate::physical_box_fragment::PhysicalBoxFragment;
use crate::physical_fragment::PhysicalFragment;
use foundation::PhysicalRect;
use crate::boundary_types::FieldsetPaintData;
use crate::internal::frame_set_layout_data::FrameSetLayoutData;
use crate::internal::layout_replaced::{LayoutReplaced, LayoutVideo};
use crate::internal::layout_pass_scope::LayoutPassScope;
use crate::internal::mathml_paint_info::MathMLPaintInfo;
use crate::internal::table_borders::TableBorders;
use crate::internal::table_fragment_data::{
    CollapsedTableBordersGeometry, GCedTableColumnGeometries,
};
use foundation::LayoutUnit;
use layout_style::style::computed_style::ComputedStyle;

impl<'a> PaintFragmentCursor<'a> {
    /// The painted fragment's live `ComputedStyle`: the same owner the
    /// LayoutObject (and its Element) holds, for the fragment's style
    /// variant (::first-line style for first-line items). Chromium
    /// `PhysicalFragment::Style()` (physical_fragment.h:300) /
    /// `FragmentItem::Style()` (fragment_item.h), which
    /// `LayoutObject::EffectiveStyle(StyleVariant)` resolves
    /// (layout_object.h `StyleRef()` for the standard variant).
    #[inline]
    pub fn Style(self) -> &'a ComputedStyle {
        match self.source {
            FragmentCursor::Physical { fragment, .. } => fragment.Style(),
            FragmentCursor::Inline { item, .. } => item.Style(),
        }
    }

    /// The painted box fragment: the physical box fragment itself, or the
    /// box fragment an inline kBox item places (`FragmentItem::BoxFragment`);
    /// None for line boxes, text items and inline boxes without one.
    #[inline]
    pub fn BoxFragment(self) -> Option<&'a PhysicalBoxFragment> {
        match self.source {
            FragmentCursor::Physical { fragment, .. } => fragment.IsBox().then(|| unsafe {
                &*foundation::To::<PhysicalBoxFragment>(fragment as *const PhysicalFragment)
            }),
            FragmentCursor::Inline { item, .. } => unsafe { item.BoxFragment().as_ref() },
        }
    }

    /// `InkOverflowRect()` of the painted box fragment or inline item
    /// (physical_box_fragment.h, fragment_item.h), in its own coordinates.
    /// Replaces `ExportInkRect` over `ViewInkOverflows`.
    #[inline]
    pub fn InkOverflowRect(self) -> Option<PhysicalRect> {
        match self.source {
            FragmentCursor::Inline { item, .. } => Some(item.InkOverflowRect()),
            FragmentCursor::Physical { .. } => self.BoxFragment().map(|box_| box_.InkOverflowRect()),
        }
    }

    /// `SelfInkOverflowRect()` of the painted box fragment or inline item.
    #[inline]
    pub fn SelfInkOverflowRect(self) -> Option<PhysicalRect> {
        match self.source {
            FragmentCursor::Inline { item, .. } => Some(item.SelfInkOverflowRect()),
            FragmentCursor::Physical { .. } => {
                self.BoxFragment().map(|box_| box_.SelfInkOverflowRect())
            }
        }
    }

    /// `PhysicalBoxFragment::ContentsInkOverflowRect()` of the painted box.
    #[inline]
    pub fn ContentsInkOverflowRect(self) -> Option<PhysicalRect> {
        self.BoxFragment().map(|box_| box_.ContentsInkOverflowRect())
    }

    /// The collapsed-border model of a table fragment
    /// (`PhysicalBoxFragment::TableCollapsedBorders()`, read by
    /// TableCollapsedBordersPainter, table_painters.cc), when it collapses.
    /// Replaces `ExportCollapsedTablePaintData` / `ViewCollapsedTable` with
    /// `TableCollapsedBordersGeometry` and the sections'
    /// `TableSectionStartRowIndex` / `TableSectionRowOffsets`.
    pub fn TableCollapsedBorders(self) -> Option<&'a TableBorders> {
        let box_ = self.BoxFragment().filter(|box_| box_.IsTable())?;
        let borders = unsafe { box_.TableCollapsedBorders().as_ref() }?;
        borders.IsCollapsed().then_some(borders)
    }

    /// `PhysicalBoxFragment::TableCollapsedBordersGeometry()` of a table.
    pub fn TableCollapsedBordersGeometry(self) -> Option<&'a CollapsedTableBordersGeometry> {
        let box_ = self.BoxFragment().filter(|box_| box_.IsTable())?;
        unsafe { box_.TableCollapsedBordersGeometry().as_ref() }
    }

    /// `PhysicalBoxFragment::TableColumnGeometries()` of a table (TablePainter
    /// column/colgroup backgrounds). Each geometry's `node` is the column's
    /// LayoutBox; its style is that box's `StyleRef()`. Replaces the column
    /// part of `ExportTablePaintData` / `ViewTable`.
    pub fn TableColumnGeometries(self) -> Option<&'a GCedTableColumnGeometries> {
        let box_ = self.BoxFragment().filter(|box_| box_.IsTable())?;
        unsafe { box_.TableColumnGeometries().as_ref() }
    }

    /// The table's stitched columns rect, computed at paint time over the
    /// table's fragments as TablePainter does (table_painters.cc
    /// ComputeColumnsRect). The grid rect is
    /// `BoxFragment()?.TableGridRect()`. Replaces the geometry part of
    /// `ExportTablePaintData` / `ViewTable`.
    pub fn TableColumnsRect(self) -> Option<PhysicalRect> {
        let box_ = self.BoxFragment().filter(|box_| box_.IsTable())?;
        Some(crate::internal::boundary::layout_boundary::ComputeTableColumnsRect(box_))
    }

    /// `PhysicalBoxFragment::GetMathMLPaintInfo()` (mathml_painter.cc) of a
    /// MathML operator or radical. None for fractions, which carry no paint
    /// info and paint from `MathMLAxisHeight` / `MathMLFractionLineThickness`
    /// over `Style()`. Replaces `ExportMathMLPaintData` / `ViewMathML`.
    pub fn GetMathMLPaintInfo(self) -> Option<&'a MathMLPaintInfo> {
        let box_ = self.BoxFragment()?;
        if !box_.HasExtraMathMLPainting() || box_.IsMathMLFraction() {
            return None;
        }
        Some(box_.GetMathMLPaintInfo())
    }

    /// `PhysicalBoxFragment::GetFrameSetLayoutData()` (frame_set_painter.cc).
    /// Replaces `ExportFrameSetPaintData` / `ViewFrameSet`.
    pub fn GetFrameSetLayoutData(self) -> Option<&'a FrameSetLayoutData> {
        unsafe { self.BoxFragment()?.GetFrameSetLayoutData().as_ref() }
    }

    /// `To<LayoutReplaced>(box_fragment.GetLayoutObject())`, the object
    /// ReplacedPainter, HTMLCanvasPainter and VideoPainter take
    /// (core/paint/replaced_painter.h, html_canvas_painter.h,
    /// video_painter.h) and read `ReplacedContentRect()` and the
    /// replaced-class predicates from. Replaces `ViewReplacedContent`.
    pub fn GetLayoutReplaced(self) -> Option<&'a LayoutReplaced> {
        let box_ = self.BoxFragment()?;
        unsafe { foundation::DynamicTo::<LayoutReplaced>(box_.GetLayoutObject()).as_ref() }
    }

    /// `To<LayoutVideo>(layout_replaced)` of a video box, the object
    /// VideoPainter takes (core/paint/video_painter.h:16-17).
    pub fn GetLayoutVideo(self) -> Option<&'a LayoutVideo> {
        let replaced = self.GetLayoutReplaced()?;
        replaced
            .IsVideo()
            .then(|| unsafe { &*(replaced as *const LayoutReplaced).cast::<LayoutVideo>() })
    }

    /// FieldsetPainter::CreateFieldsetPaintInfo (core/paint/
    /// fieldset_painter.cc:25-71) of a fieldset container fragment, computed
    /// at paint time from the fragment and its rendered legend, as the
    /// painter does; None for any other fragment. Replaces `ViewFieldset`.
    pub fn CreateFieldsetPaintInfo(self) -> Option<FieldsetPaintData> {
        let box_ = self.BoxFragment().filter(|box_| box_.IsFieldsetContainer())?;
        Some(crate::internal::boundary::layout_boundary::ComputeFieldsetPaintInfo(box_))
    }
}

/// MathAxisHeight (core/layout/mathml/math_layout_utils.cc), the paint-time
/// call MathMLPainter::PaintFractionBar makes on the fragment's style.
pub fn MathMLAxisHeight(style: &ComputedStyle) -> LayoutUnit {
    let support = LayoutPassScope::ResidentMathMLSupport();
    let Some(axis_height) = support.axis_height else {
        std::panic::panic_any(foundation::UnsupportedLayout::new(
            "MathML fraction paint module is not installed",
        ));
    };
    axis_height(style)
}

/// FractionLineThickness (math_layout_utils.cc), read by
/// MathMLPainter::PaintFractionBar.
pub fn MathMLFractionLineThickness(style: &ComputedStyle) -> LayoutUnit {
    let support = LayoutPassScope::ResidentMathMLSupport();
    let Some(fraction_rule_thickness) = support.fraction_rule_thickness else {
        std::panic::panic_any(foundation::UnsupportedLayout::new(
            "MathML fraction paint module is not installed",
        ));
    };
    fraction_rule_thickness(style)
}

/// GetRadicalVerticalParameters(style, has_index) (math_layout_utils.cc):
/// the vertical gap and rule thickness MathMLPainter::PaintRadicalSymbol
/// reads. `has_index` is MathMLRadicalElement::HasIndex (an mroot).
pub fn MathMLRadicalVerticalGapAndRuleThickness(
    style: &ComputedStyle,
    has_index: bool,
) -> (LayoutUnit, LayoutUnit) {
    let support = LayoutPassScope::ResidentMathMLSupport();
    let Some(radical_metrics) = support.radical_metrics else {
        std::panic::panic_any(foundation::UnsupportedLayout::new(
            "MathML radical paint module is not installed",
        ));
    };
    let mut vertical_gap = LayoutUnit::default();
    let mut rule_thickness = LayoutUnit::default();
    radical_metrics(style, has_index, &mut vertical_gap, &mut rule_thickness);
    (vertical_gap, rule_thickness)
}

/// The text run MathMLPainter::PaintStretchyOrLargeOperator hands
/// `GraphicsContext::DrawText(*style.GetFont(), {operator_character,
/// operator_shape_result_view})` (mathml_painter.cc:34-49), as paint glyph
/// runs built at paint time from `info`'s live ShapeResultView with the
/// painted fragment's `Style()`. Glyph offsets are relative to the text
/// origin, which the painter places at the operator's baseline point.
pub fn MathMLOperatorGlyphRuns(
    info: &MathMLPaintInfo,
    style: &ComputedStyle,
) -> Vec<paint_input_types::PaintGlyphRun> {
    let mut runs = Vec::new();
    crate::internal::boundary::layout_boundary::MathMLOperatorGlyphRuns(info, style, &mut runs);
    runs
}
