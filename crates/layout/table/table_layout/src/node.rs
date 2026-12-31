#![allow(non_snake_case)]
use layout_base::internal::table_node::TableNode;

// cpp: layoutng_table/table_node.cc:60-81
pub fn TableNodeAllowColumnPercentagesFromTable(
    node: &TableNode,
    layout_pass: bool,
) -> bool {
    if node.Style().LogicalWidth().HasMaxContent() {
        return false;
    }
    if layout_pass {
        return true;
    }
    let mut block = unsafe { &*node.GetLayoutBox() }.ContainingBlock();
    while !unsafe { &*block }.IsLayoutView() {
        let object = unsafe { &*block };
        if object.IsTableCell() || object.IsFlexibleBox() || object.IsLayoutGridOrGridLanes() {
            return false;
        }
        block = object.ContainingBlock();
    }
    true
}

// cpp: layoutng_table/table_node.cc:13-30
pub fn TableNodeGetTableBordersFromTable(
    node: &TableNode,
) -> *const layout_base::internal::table_borders::TableBorders {
    let _trace = browser_tracing::span("layout", "table_layout.ResolveBorders");
    use crate::table::LayoutTable;
    use foundation::To;
    let table = unsafe { &mut *To::<LayoutTable>(node.GetLayoutBox()) };
    let mut borders = table.GetCachedTableBorders();
    if borders.is_null() {
        borders = crate::borders::TableBordersComputeFromTable(node);
        table.SetCachedTableBorders(borders);
    } else {
        #[cfg(debug_assertions)]
        {
            let duplicate = crate::borders::TableBordersComputeFromTable(node);
            debug_assert!(crate::borders::TableBordersEqualFromTable(
                unsafe { &*duplicate },
                unsafe { &*borders },
            ));
        }
    }
    borders
}
// cpp: layoutng_table/table_node.cc:32-34
pub fn TableNodeGetTableBordersStrutFromTable(
    node: &TableNode,
) -> *const layout_geometry::geometry::box_strut::BoxStrut {
    unsafe { &*TableNodeGetTableBordersFromTable(node) }.TableBorder()
}
// cpp: layoutng_table/table_node.cc:36-49
pub fn TableNodeGetColumnConstraintsFromTable(
    node: &TableNode,
    grouped: &crate::types::TableGroupedChildren,
    border_padding: &layout_geometry::geometry::box_strut::BoxStrut,
) -> Option<std::sync::Arc<crate::types::Columns>> {
    let _trace = browser_tracing::span("layout", "table_layout.ResolveColumnConstraints");
    let table =
        unsafe { &mut *foundation::To::<crate::table::LayoutTable>(node.GetLayoutBox()) };
    let mut columns = table.CloneCachedTableColumnConstraints();
    if columns.is_none() {
        columns = Some(crate::constraints::ComputeColumnConstraints(
            node,
            grouped,
            unsafe { &*TableNodeGetTableBordersFromTable(node) },
            border_padding,
        ));
        table.SetCachedTableColumnConstraints(columns.clone());
    }
    columns
}

// cpp: layoutng_table/table_node.cc:47-51
pub fn TableNodeComputeTableInlineSizeFromTable(
    node: &TableNode,
    space: &layout_base::internal::constraint_space::ConstraintSpace,
    border_padding: &layout_geometry::geometry::box_strut::BoxStrut,
) -> foundation::LayoutUnit {
    let _trace = browser_tracing::span("layout", "table_layout.ComputeInlineSize");
    crate::sizing::ComputeTableInlineSize(node, space, border_padding)
}
// cpp: layoutng_table/table_node.cc:53-58
pub fn TableNodeComputeCaptionBlockSizeFromTable(
    node: &TableNode,
    space: &layout_base::internal::constraint_space::ConstraintSpace,
) -> foundation::LayoutUnit {
    let _trace = browser_tracing::span("layout", "table_layout.ComputeCaptionBlockSize");
    let geometry = layout_base::internal::length_utils::CalculateInitialFragmentGeometry(
        space,
        node,
        std::ptr::null(),
        false,
    );
    crate::sizing::ComputeTableCaptionBlockSize(node, &geometry, space)
}
