//! LayoutTableCell paint invalidation during PrePaint.
//!
//! Source: Chromium revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! `third_party/blink/renderer/core/paint/table_cell_paint_invalidator.{h,cc}`.

use foundation::{IsFullPaintInvalidationReason, PaintInvalidationReason};
use layout::result::FragmentPaintData;
use layout::object::LayoutObject;
use paint_input_types::layout_input::Offset;

use crate::block_paint_invalidator::BlockPaintInvalidator;
use crate::paint_invalidator::PaintInvalidatorContext;

pub struct TableCellPaintInvalidator;

impl TableCellPaintInvalidator {
    /// Source: `table_cell_paint_invalidator.cc:41-42`: `context_.old_paint_offset
    /// != fragment_data->PaintOffset()` (see ObjectPaintInvalidator::
    /// ComputePaintInvalidationReason for the offset spaces) or
    /// `cell_.StitchedSize() != cell_.PreviousSize()`, the LayoutBox previous
    /// size that PreviousGeometry reads.
    pub fn CellGeometryChanged(
        fragment: &FragmentPaintData,
        previous: Option<&FragmentPaintData>,
        old_paint_offset: Option<Offset>,
        new_paint_offset: Offset,
    ) -> bool {
        old_paint_offset.is_some_and(|old| old != new_paint_offset)
            || crate::box_paint_invalidator::PreviousGeometry(fragment, previous)
                .is_some_and(|old| old.size != StitchedSize(fragment))
    }

    /// Source: `table_cell_paint_invalidator.cc:17-32`. The caller performs
    /// the row/section/table walk in source order while unwinding the physical
    /// fragment tree after the cell has been visited.
    pub fn InvalidateContainerForCellGeometryChange(container: &mut FragmentPaintData) {
        let current = container
            .paint
            .DisplayItemClientState()
            .invalidation_reason
            .unwrap_or(PaintInvalidationReason::kNone);
        if !IsFullPaintInvalidationReason(current) && PaintInvalidationReason::kLayout > current {
            // container_context.painting_layer->SetNeedsRepaint().
            container.paint.SetPaintingLayerNeedsRepaint();
            crate::object_paint_invalidator::ObjectPaintInvalidator::InvalidateDisplayItemClient(
                container,
                PaintInvalidationReason::kLayout,
            );
        }
    }

    /// Source: `table_cell_paint_invalidator.cc:36-69` for the cell's own
    /// BlockPaintInvalidator call. Ancestor invalidation is applied separately
    /// because immutable fragment ownership makes it an upward result.
    pub fn ComputePaintInvalidationReason(
        fragment: &FragmentPaintData,
        previous: Option<&FragmentPaintData>,
        old_paint_offset: Option<Offset>,
        new_paint_offset: Offset,
        context: PaintInvalidatorContext,
        reason: PaintInvalidationReason,
    ) -> PaintInvalidationReason {
        BlockPaintInvalidator::ComputePaintInvalidationReason(
            fragment,
            previous,
            old_paint_offset,
            new_paint_offset,
            context,
            reason,
        )
    }

    /// Source: `table_cell_paint_invalidator.cc:44-66`: the row and section
    /// repaint for their own `StyleRef().HasBackground()`, the table for its
    /// background, collapsed borders or a column / column-group background
    /// (`col->StyleRef().HasBackground()`), all read from the live objects.
    pub fn ContainerPaintsCellGeometry(container: &FragmentPaintData) -> bool {
        let Some(object) = container.GetLayoutObject() else {
            return false;
        };
        if object.IsTableRow() || object.IsTableSection() {
            return object.StyleRef().HasBackground();
        }
        if !object.IsTable() {
            return false;
        }
        object.StyleRef().HasBackground()
            || container.ViewHasCollapsedBorders()
            || TableColumnsHaveBackground(container)
    }

    /// Applies the next row/section/table step while unwinding. Returns
    /// whether the geometry-change result must continue toward another
    /// ancestor; the table is the last container in Chromium's source order.
    pub fn InvalidateAncestorAndPropagate(container: &mut FragmentPaintData) -> bool {
        let propagate = !container.GetLayoutObject().is_some_and(LayoutObject::IsTable);
        if Self::ContainerPaintsCellGeometry(container) {
            Self::InvalidateContainerForCellGeometryChange(container);
        }
        propagate
    }
}

/// Whether a column or column group of the table paints a background: each
/// `PhysicalBoxFragment::TableColumnGeometries()` entry's column LayoutBox
/// `StyleRef().HasBackground()` (table_cell_paint_invalidator.cc:55-60,
/// table_painters.cc:866), borrowed from the table's resident fragment.
fn TableColumnsHaveBackground(table: &FragmentPaintData) -> bool {
    let Some(columns) = table
        .ResidentBoxFragment()
        .and_then(|fragment| unsafe { fragment.TableColumnGeometries().as_ref() })
    else {
        return false;
    };
    columns.iter().any(|column| {
        unsafe { column.node.GetLayoutBox().as_ref() }
            .is_some_and(|column_box| column_box.StyleRef().HasBackground())
    })
}

fn StitchedSize(fragment: &FragmentPaintData) -> paint_input_types::layout_input::Size {
    fragment
        .ViewStitchedDecoration()
        .as_ref()
        .map_or(fragment.ViewSize(), |decoration| decoration.size)
}

#[cfg(test)]
mod tests {
    // TODO(LC2): the container fixtures below set the projected `display` /
    // `has_background` copies; ContainerPaintsCellGeometry now reads the live
    // LayoutObject, so they need DOM-built table fixtures.
    use super::*;
    use layout::values::Display;
    use paint_input_types::layout_input::Size;

    #[test]
    fn cell_size_change_is_geometry_change() {
        let mut old = FragmentPaintData::default();
        old.size = Size {
            width: 40.0,
            height: 20.0,
        };
        let mut current = old.clone();
        current.size.width = 50.0;
        assert!(TableCellPaintInvalidator::CellGeometryChanged(
            &current,
            Some(&old),
            Some(Offset::default()),
            Offset::default(),
        ));
    }

    #[test]
    fn container_gets_layout_reason_unless_already_fully_invalidated() {
        let mut row = FragmentPaintData::default();
        row.paint.display = Display::kTableRow;
        row.paint.has_background = true;
        TableCellPaintInvalidator::InvalidateContainerForCellGeometryChange(&mut row);
        assert_eq!(
            row.paint.display_item_client_invalidation_reason,
            Some(PaintInvalidationReason::kLayout)
        );

        row.paint.display_item_client_invalidation_reason = Some(PaintInvalidationReason::kStyle);
        TableCellPaintInvalidator::InvalidateContainerForCellGeometryChange(&mut row);
        assert_eq!(
            row.paint.display_item_client_invalidation_reason,
            Some(PaintInvalidationReason::kStyle)
        );
    }

    #[test]
    fn row_and_section_propagate_but_table_finishes_the_ancestor_walk() {
        for display in [Display::kTableRow, Display::kTableSection] {
            let mut container = FragmentPaintData::default();
            container.paint.display = display;
            assert!(TableCellPaintInvalidator::InvalidateAncestorAndPropagate(
                &mut container
            ));
        }
        let mut table = FragmentPaintData::default();
        table.paint.display = Display::kTable;
        assert!(!TableCellPaintInvalidator::InvalidateAncestorAndPropagate(
            &mut table
        ));
    }
}
