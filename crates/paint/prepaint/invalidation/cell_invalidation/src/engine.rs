//! LayoutTableCell paint invalidation during PrePaint.
//!
//! Source: Chromium revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! `third_party/blink/renderer/core/paint/table_cell_paint_invalidator.{h,cc}`.

use foundation::{IsFullPaintInvalidationReason, PaintInvalidationReason};
use layout::object::LayoutObject;
use layout::result::FragmentPaintData;
use paint_input_types::layout_input::Offset;

/// The walk visits table ancestors when unwinding. The parent applies
/// the requested client change through its selected object engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellAncestorUpdate {
    pub invalidate: bool,
    pub propagate: bool,
}

// Kept: TableCellPaintInvalidator, impl in cell_invalidation.
pub trait ICellInvalidationEngine {
    fn ResetForDocument(&mut self) {}
    fn GeometryChanged(
        &self,
        fragment: &FragmentPaintData,
        old_offset: Option<Offset>,
        offset: Offset,
    ) -> bool;
    fn AncestorUpdate(&self, container: &FragmentPaintData) -> CellAncestorUpdate;
}

pub struct TableCellPaintInvalidator;

impl ICellInvalidationEngine for TableCellPaintInvalidator {
    fn GeometryChanged(
        &self,
        fragment: &FragmentPaintData,
        old_offset: Option<Offset>,
        offset: Offset,
    ) -> bool {
        Self::CellGeometryChanged(fragment, None, old_offset, offset)
    }
    fn AncestorUpdate(&self, container: &FragmentPaintData) -> CellAncestorUpdate {
        CellAncestorUpdate {
            invalidate: Self::ContainerPaintsCellGeometry(container)
                && Self::NeedsLayoutInvalidation(container),
            propagate: !container
                .GetLayoutObject()
                .is_some_and(LayoutObject::IsTable),
        }
    }
}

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
            || fragment
                .paint
                .PreviousBoxGeometry()
                .map(|old| old.size)
                .or_else(|| previous.map(StitchedSize))
                .is_some_and(|size| size != StitchedSize(fragment))
    }

    /// table_cell_paint_invalidator.cc:17-32. Preserve a stronger reason.
    fn NeedsLayoutInvalidation(container: &FragmentPaintData) -> bool {
        let current = container
            .paint
            .DisplayItemClientState()
            .invalidation_reason
            .unwrap_or(PaintInvalidationReason::kNone);
        !IsFullPaintInvalidationReason(current) && PaintInvalidationReason::kLayout > current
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
    use super::*;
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
        assert!(TableCellPaintInvalidator::NeedsLayoutInvalidation(&row));
        row.paint.display_item_client_invalidation_reason = Some(PaintInvalidationReason::kStyle);
        assert!(!TableCellPaintInvalidator::NeedsLayoutInvalidation(&row));
    }
}
