use super::super::table_borders::TableBorders;
use foundation::{GCedHeapVector, LayoutUnit, Member, Visitor};
use layout_geometry::geometry::logical_rect::LogicalRect;
use std::rc::Rc;

use super::super::layout_input_node::LayoutInputNode;

#[derive(Clone)]
pub struct TableColumnGeometry {
    pub start_column: u32,
    pub span: u32,
    pub inline_offset: LayoutUnit,
    pub inline_size: LayoutUnit,
    pub node: LayoutInputNode,
}

impl PartialEq for TableColumnGeometry {
    fn eq(&self, other: &Self) -> bool {
        self.start_column == other.start_column
            && self.span == other.span
            && self.inline_offset == other.inline_offset
            && self.inline_size == other.inline_size
            && self.node == other.node
    }
}

#[allow(non_snake_case)]
impl TableColumnGeometry {
    pub fn new(
        start_column: u32,
        span: u32,
        inline_offset: LayoutUnit,
        inline_size: LayoutUnit,
        node: LayoutInputNode,
    ) -> Self {
        Self {
            start_column,
            span,
            inline_offset,
            inline_size,
            node,
        }
    }

    pub fn Trace(&self, visitor: &mut Visitor) {
        visitor.Trace(&self.node);
    }
}

pub type TableColumnGeometries = Vec<TableColumnGeometry>;
pub type GCedTableColumnGeometries = GCedHeapVector<TableColumnGeometry>;

#[derive(Clone, Default)]
pub struct CollapsedTableBordersGeometry {
    pub columns: Vec<LayoutUnit>,
}

#[allow(non_snake_case)]
impl CollapsedTableBordersGeometry {
    pub fn CheckSameForSimplifiedLayout(&self, other: &Self) {
        debug_assert!(self.columns == other.columns);
    }
}

/// Final table geometry shared by a physical fragment and its simplified
/// successors. The column count includes anonymous columns without a col node.
pub struct TableGridGeometry {
    pub rect: LogicalRect,
    pub column_count: u32,
    pub columns: GCedTableColumnGeometries,
    pub borders: Member<TableBorders>,
    pub collapsed: Option<CollapsedTableBordersGeometry>,
}

/// Only the table root and sections own arrays. A cell carries its index
/// inline. Cloning the record for simplified layout shares immutable storage.
#[derive(Clone)]
pub(crate) enum TableFragmentData {
    Grid(Rc<TableGridGeometry>),
    Section {
        start: u32,
        offsets: Rc<Vec<LayoutUnit>>,
    },
    Cell(u32),
}

impl TableFragmentData {
    pub(crate) fn grid(&self) -> Option<&TableGridGeometry> {
        match self {
            Self::Grid(grid) => Some(grid),
            _ => None,
        }
    }
}

impl foundation::Traceable for TableFragmentData {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        if let Self::Grid(grid) = self {
            visitor.Trace(&grid.borders);
            visitor.Trace(&grid.columns);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simplified_fragments_share_grid_and_row_storage() {
        let original = TableFragmentData::Grid(Rc::new(TableGridGeometry {
            rect: Default::default(),
            column_count: 3,
            columns: Default::default(),
            borders: Default::default(),
            collapsed: None,
        }));
        let next = original.clone();
        assert!(std::ptr::eq(original.grid().unwrap(), next.grid().unwrap()));
        drop(original);
        assert_eq!(next.grid().unwrap().column_count, 3);

        let offsets = Rc::new(vec![LayoutUnit::default(), LayoutUnit::from_signed(10)]);
        let section = TableFragmentData::Section {
            start: 5,
            offsets: offsets.clone(),
        };
        let TableFragmentData::Section {
            start,
            offsets: reused,
        } = section.clone()
        else {
            unreachable!()
        };
        assert_eq!(start, 5);
        assert!(Rc::ptr_eq(&offsets, &reused));
    }
}
